//! Generic OIDC Authorization Code + PKCE flow with WebCrypto RS256 JWKS verification.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use wasm_bindgen::JsCast;
use worker::*;

use crate::auth::session::{
    clear_session_cookie, create_session, delete_session, require_csrf_header,
};
use crate::crypto::subtle_crypto;
use crate::db::{count_query, js_i64, js_opt_str, row_str};
use crate::helpers::{
    env_opt, generate_id, generate_token, is_dev_mode, json_error, json_response, normalize_email,
    now_epoch_secs, now_iso, public_base_url, secret_opt,
};
use crate::types::UserRole;

const OIDC_STATE_TTL_SECS: i64 = 600;

#[derive(Deserialize)]
struct OidcDiscovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}

#[derive(Debug, Deserialize)]
struct IdTokenClaims {
    iss: String,
    sub: String,
    email: Option<String>,
    name: Option<String>,
    preferred_username: Option<String>,
    nonce: Option<String>,
    aud: serde_json::Value,
    exp: i64,
}

/// Sanitize a post-login redirect path so open redirects are impossible.
pub fn sanitize_redirect_path(raw: Option<&str>) -> String {
    match raw {
        Some(p) if p.starts_with('/') && !p.starts_with("//") && !p.contains('\\') => p.to_string(),
        _ => "/".to_string(),
    }
}

/// Compute PKCE S256 challenge (`BASE64URL(SHA256(verifier))`).
pub fn pkce_challenge(verifier: &str) -> String {
    let mut h = Sha256::new();
    h.update(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(h.finalize())
}

fn email_is_admin(env: &Env, email: &str) -> bool {
    let Some(raw) = env_opt(env, "OIDC_ADMIN_EMAILS") else {
        return false;
    };
    let lower = email.to_ascii_lowercase();
    raw.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .any(|entry| !entry.is_empty() && entry == lower)
}

async fn fetch_discovery(issuer: &str) -> Result<OidcDiscovery> {
    let url_str = format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    );
    let url = Url::parse(&url_str).map_err(|_| Error::from("Invalid OIDC_ISSUER URL"))?;
    let mut resp = Fetch::Url(url).send().await?;
    if resp.status_code() >= 400 {
        return Err(Error::from(format!(
            "OIDC discovery failed with status {}",
            resp.status_code()
        )));
    }
    resp.json().await
}

fn redirect_uri(env: &Env, req: &Request) -> String {
    format!("{}/auth/callback", public_base_url(env, Some(req)))
}

/// `GET /auth/login` — start Authorization Code + PKCE flow.
pub async fn handle_login(req: Request, env: Env) -> Result<Response> {
    let Some(issuer) = env_opt(&env, "OIDC_ISSUER") else {
        return json_error(
            "oidc_not_configured",
            "OIDC_ISSUER is not configured on this deployment.",
            503,
        );
    };
    let Some(client_id) = env_opt(&env, "OIDC_CLIENT_ID") else {
        return json_error(
            "oidc_not_configured",
            "OIDC_CLIENT_ID is not configured on this deployment.",
            503,
        );
    };
    let scopes = env_opt(&env, "OIDC_SCOPES").unwrap_or_else(|| "openid email profile".to_string());

    let redirect_to = req.url().ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "next")
            .map(|(_, v)| v.to_string())
    });
    let safe_redirect = sanitize_redirect_path(redirect_to.as_deref());

    let discovery = fetch_discovery(&issuer).await?;
    let state = generate_token()?;
    let pkce_verifier = generate_token()?;
    let nonce = generate_token()?;
    let challenge = pkce_challenge(&pkce_verifier);
    let now = now_epoch_secs();
    let created_at = now_iso();

    let db = env.d1("DB")?;
    db.prepare(
        "INSERT INTO oidc_states (state, pkce_verifier, nonce, redirect_to, expires_at, created_at) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&[
        state.clone().into(),
        pkce_verifier.into(),
        nonce.clone().into(),
        safe_redirect.into(),
        js_i64(now + OIDC_STATE_TTL_SECS),
        created_at.into(),
    ])?
    .run()
    .await?;

    let cb = redirect_uri(&env, &req);
    let auth_url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
        discovery.authorization_endpoint,
        urlencoding::encode(&client_id),
        urlencoding::encode(&cb),
        urlencoding::encode(&scopes),
        urlencoding::encode(&state),
        urlencoding::encode(&nonce),
        urlencoding::encode(&challenge),
    );

    let headers = Headers::new();
    headers.set("Location", &auth_url)?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::empty()?.with_status(302).with_headers(headers))
}

/// `GET /auth/callback` — exchange code, verify RS256 ID token via JWKS, create session.
pub async fn handle_callback(req: Request, env: Env) -> Result<Response> {
    let url = req.url()?;
    let mut code = None;
    let mut state = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.to_string()),
            "state" => state = Some(v.to_string()),
            _ => {}
        }
    }
    let Some(code) = code.filter(|s| !s.is_empty()) else {
        return json_error("missing_code", "Authorization code is missing.", 400);
    };
    let Some(state) = state.filter(|s| !s.is_empty()) else {
        return json_error("missing_state", "OIDC state parameter is missing.", 400);
    };

    let db = env.d1("DB")?;
    let state_row = db
        .prepare(
            "SELECT pkce_verifier, nonce, redirect_to, expires_at FROM oidc_states WHERE state = ?",
        )
        .bind(&[state.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;

    // Always consume the state row immediately to prevent replay.
    let _ = db
        .prepare("DELETE FROM oidc_states WHERE state = ?")
        .bind(&[state.into()])?
        .run()
        .await;

    let Some(state_row) = state_row else {
        return json_error("invalid_state", "OIDC state is invalid or expired.", 400);
    };
    let expires_at = state_row
        .get("expires_at")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(0);
    if now_epoch_secs() > expires_at {
        return json_error("expired_state", "OIDC state has expired.", 400);
    }

    let pkce_verifier = row_str(&state_row, "pkce_verifier");
    let expected_nonce = row_str(&state_row, "nonce");
    let redirect_to = sanitize_redirect_path(Some(&row_str(&state_row, "redirect_to")));

    let issuer =
        env_opt(&env, "OIDC_ISSUER").ok_or_else(|| Error::from("OIDC_ISSUER is not configured"))?;
    let client_id = env_opt(&env, "OIDC_CLIENT_ID")
        .ok_or_else(|| Error::from("OIDC_CLIENT_ID is not configured"))?;
    let client_secret = secret_opt(&env, "OIDC_CLIENT_SECRET");
    let discovery = fetch_discovery(&issuer).await?;

    let cb = redirect_uri(&env, &req);
    let mut form_body = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        urlencoding::encode(&code),
        urlencoding::encode(&cb),
        urlencoding::encode(&client_id),
        urlencoding::encode(&pkce_verifier),
    );
    if let Some(secret) = client_secret {
        form_body.push_str("&client_secret=");
        form_body.push_str(&urlencoding::encode(&secret));
    }

    let headers = Headers::new();
    headers.set("Content-Type", "application/x-www-form-urlencoded")?;
    headers.set("Accept", "application/json")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(form_body.into()));
    let token_req = Request::new_with_init(&discovery.token_endpoint, &init)?;
    let mut token_resp = Fetch::Request(token_req).send().await?;
    if token_resp.status_code() >= 400 {
        console_log!("OIDC token exchange failed: {}", token_resp.status_code());
        return json_error(
            "token_exchange_failed",
            "Failed to exchange OIDC code.",
            502,
        );
    }
    let token_data: TokenResponse = token_resp.json().await?;

    let claims = verify_id_token(
        &token_data.id_token,
        &discovery.issuer,
        &client_id,
        &expected_nonce,
        &discovery.jwks_uri,
    )
    .await?;

    let raw_email = claims
        .email
        .or(claims.preferred_username.clone())
        .unwrap_or_default();
    let Some(email) = normalize_email(&raw_email) else {
        return json_error(
            "missing_email",
            "OIDC token did not include a valid email.",
            403,
        );
    };
    let name = claims.name.or(claims.preferred_username);

    let user_id = upsert_oidc_user(&env, &db, &claims.sub, &email, name.as_deref()).await?;
    let cookie = create_session(&req, &db, &user_id).await?;

    let resp_headers = Headers::new();
    resp_headers.set("Location", &redirect_to)?;
    resp_headers.set("Cache-Control", "no-store")?;
    resp_headers.set("Set-Cookie", &cookie)?;
    Ok(Response::empty()?
        .with_status(302)
        .with_headers(resp_headers))
}

async fn upsert_oidc_user(
    env: &Env,
    db: &D1Database,
    sub: &str,
    email: &str,
    name: Option<&str>,
) -> Result<String> {
    let now = now_iso();
    let existing = db
        .prepare(
            "SELECT id, role FROM users WHERE oidc_sub = ? OR email = ? COLLATE NOCASE LIMIT 1",
        )
        .bind(&[sub.into(), email.into()])?
        .first::<serde_json::Value>(None)
        .await?;

    if let Some(row) = existing {
        let id = row_str(&row, "id");
        let existing_role = row_str(&row, "role");
        let role = if email_is_admin(env, email) {
            UserRole::Admin.as_db()
        } else {
            existing_role.as_str()
        };
        db.prepare(
            "UPDATE users SET oidc_sub = ?, email = ?, name = COALESCE(?, name), role = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&[
            sub.into(),
            email.into(),
            js_opt_str(name),
            role.into(),
            now.into(),
            id.clone().into(),
        ])?
        .run()
        .await?;
        return Ok(id);
    }

    let total_users = count_query(db, "SELECT COUNT(*) AS cnt FROM users", &[]).await?;
    let role = if email_is_admin(env, email)
        || (env_opt(env, "OIDC_ADMIN_EMAILS").is_none() && total_users == 0)
    {
        UserRole::Admin
    } else {
        UserRole::Viewer
    };
    let id = generate_id();
    db.prepare(
        "INSERT INTO users (id, oidc_sub, email, name, role, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        sub.into(),
        email.into(),
        js_opt_str(name),
        role.as_db().into(),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;
    Ok(id)
}

async fn verify_id_token(
    token: &str,
    expected_iss: &str,
    expected_aud: &str,
    expected_nonce: &str,
    jwks_uri: &str,
) -> Result<IdTokenClaims> {
    let mut parts = token.split('.');
    let (Some(header_b64), Some(payload_b64), Some(sig_b64), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Error::from("Invalid JWT structure"));
    };

    let header: serde_json::Value = decode_jwt_part(header_b64)?;
    if header.get("alg").and_then(|v| v.as_str()) != Some("RS256") {
        return Err(Error::from(
            "Unsupported ID token algorithm; expected RS256",
        ));
    }
    let kid = header.get("kid").and_then(|v| v.as_str());

    let claims: IdTokenClaims = decode_jwt_part(payload_b64)?;
    if claims.iss.trim_end_matches('/') != expected_iss.trim_end_matches('/') {
        return Err(Error::from("ID token issuer mismatch"));
    }
    let aud_ok = match &claims.aud {
        serde_json::Value::String(s) => s == expected_aud,
        serde_json::Value::Array(arr) => arr.iter().any(|v| v.as_str() == Some(expected_aud)),
        _ => false,
    };
    if !aud_ok {
        return Err(Error::from("ID token audience mismatch"));
    }
    if claims.exp < now_epoch_secs() {
        return Err(Error::from("ID token expired"));
    }
    if claims.nonce.as_deref() != Some(expected_nonce) {
        return Err(Error::from("ID token nonce mismatch"));
    }

    let jwks_url = Url::parse(jwks_uri).map_err(|_| Error::from("Invalid JWKS URI"))?;
    let mut jwks_resp = Fetch::Url(jwks_url).send().await?;
    let jwks: serde_json::Value = jwks_resp.json().await?;
    let keys = jwks
        .get("keys")
        .and_then(|v| v.as_array())
        .ok_or_else(|| Error::from("Invalid JWKS document"))?;

    let jwk = keys
        .iter()
        .find(|k| match kid {
            Some(expected_kid) => k.get("kid").and_then(|v| v.as_str()) == Some(expected_kid),
            None => k.get("kty").and_then(|v| v.as_str()) == Some("RSA"),
        })
        .ok_or_else(|| Error::from("No matching RSA key in JWKS"))?;

    let subtle = subtle_crypto()?;
    let algorithm = js_sys::Object::new();
    js_sys::Reflect::set(&algorithm, &"name".into(), &"RSASSA-PKCS1-v1_5".into())
        .map_err(|_| Error::from("reflect name"))?;
    js_sys::Reflect::set(&algorithm, &"hash".into(), &"SHA-256".into())
        .map_err(|_| Error::from("reflect hash"))?;

    let jwk_str = serde_json::to_string(jwk).map_err(|e| Error::from(format!("jwk json: {e}")))?;
    let jwk_obj: js_sys::Object = js_sys::JSON::parse(&jwk_str)
        .map_err(|_| Error::from("jwk parse"))?
        .dyn_into()
        .map_err(|_| Error::from("jwk not object"))?;
    let usages = js_sys::Array::new();
    usages.push(&"verify".into());

    let key_promise = subtle
        .import_key_with_object("jwk", &jwk_obj, &algorithm, false, &usages)
        .map_err(|_| Error::from("JWKS importKey failed"))?;
    let crypto_key: web_sys::CryptoKey = wasm_bindgen_futures::JsFuture::from(key_promise)
        .await
        .map_err(|_| Error::from("JWKS importKey await failed"))?
        .into();

    let signed_input = format!("{header_b64}.{payload_b64}");
    let signature = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| Error::from("Invalid JWT signature encoding"))?;
    let verify_promise = subtle
        .verify_with_object_and_buffer_source_and_buffer_source(
            &algorithm,
            &crypto_key,
            &js_sys::Uint8Array::from(signature.as_slice()),
            &js_sys::Uint8Array::from(signed_input.as_bytes()),
        )
        .map_err(|_| Error::from("JWT verify call failed"))?;
    let valid = wasm_bindgen_futures::JsFuture::from(verify_promise)
        .await
        .map_err(|_| Error::from("JWT verify await failed"))?
        .as_bool()
        .unwrap_or(false);
    if !valid {
        return Err(Error::from("ID token signature verification failed"));
    }

    Ok(claims)
}

fn decode_jwt_part<T: serde::de::DeserializeOwned>(part: &str) -> Result<T> {
    let bytes = URL_SAFE_NO_PAD
        .decode(part)
        .map_err(|e| Error::from(format!("jwt base64: {e}")))?;
    serde_json::from_slice(&bytes).map_err(|e| Error::from(format!("jwt json: {e}")))
}

/// `POST /auth/logout` — delete session and clear cookie.
pub async fn handle_logout(req: Request, env: Env) -> Result<Response> {
    if let Some(resp) = require_csrf_header(&req) {
        return resp;
    }
    let db = env.d1("DB")?;
    delete_session(&req, &db).await?;
    let headers = Headers::new();
    headers.set("Content-Type", "application/json; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    headers.set("Set-Cookie", &clear_session_cookie(&req))?;
    Ok(Response::ok(r#"{"ok":true}"#)?.with_headers(headers))
}

/// `POST /auth/dev-login` — local-development shortcut gated strictly on `DEV_MODE=1`.
pub async fn handle_dev_login(mut req: Request, env: Env) -> Result<Response> {
    if !is_dev_mode(&env) {
        return json_error("not_found", "Not Found", 404);
    }
    let body = req.json::<serde_json::Value>().await.unwrap_or_default();
    let email = body
        .get("email")
        .and_then(|v| v.as_str())
        .and_then(normalize_email)
        .unwrap_or_else(|| "dev@local.test".to_string());
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| email.split('@').next().map(str::to_string));
    let role = body
        .get("role")
        .and_then(|v| v.as_str())
        .map(UserRole::from_db)
        .unwrap_or(UserRole::Admin);

    let db = env.d1("DB")?;
    let now = now_iso();
    let existing = db
        .prepare("SELECT id FROM users WHERE email = ? COLLATE NOCASE")
        .bind(&[email.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;

    let user_id = match existing {
        Some(row) => {
            let id = row_str(&row, "id");
            db.prepare(
                "UPDATE users SET name = COALESCE(?, name), role = ?, updated_at = ? WHERE id = ?",
            )
            .bind(&[
                js_opt_str(name.as_deref()),
                role.as_db().into(),
                now.into(),
                id.clone().into(),
            ])?
            .run()
            .await?;
            id
        }
        None => {
            let id = generate_id();
            db.prepare(
                "INSERT INTO users (id, oidc_sub, email, name, role, created_at, updated_at) \
                 VALUES (?, NULL, ?, ?, ?, ?, ?)",
            )
            .bind(&[
                id.clone().into(),
                email.clone().into(),
                js_opt_str(name.as_deref()),
                role.as_db().into(),
                now.clone().into(),
                now.into(),
            ])?
            .run()
            .await?;
            id
        }
    };

    let cookie = create_session(&req, &db, &user_id).await?;
    let mut resp = json_response(
        &serde_json::json!({
            "ok": true,
            "userId": user_id,
            "email": email,
            "role": role.as_db(),
        }),
        200,
    )?;
    resp.headers_mut().set("Set-Cookie", &cookie)?;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        // RFC 7636 Appendix B test vector.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn sanitize_redirect_path_blocks_open_redirects() {
        assert_eq!(sanitize_redirect_path(Some("/app/digests")), "/app/digests");
        assert_eq!(sanitize_redirect_path(Some("https://evil.example")), "/");
        assert_eq!(sanitize_redirect_path(Some("//evil.example")), "/");
        assert_eq!(sanitize_redirect_path(Some("/\\evil")), "/");
        assert_eq!(sanitize_redirect_path(None), "/");
    }
}

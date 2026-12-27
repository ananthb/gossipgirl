//! Generic OIDC Authorization Code + PKCE flow with WebCrypto RS256 JWKS verification.

use std::collections::HashMap;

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
use crate::db::{count_query, js_bool, js_i64, js_opt_str, row_str};
use crate::helpers::{
    env_opt, generate_id, generate_token, is_dev_mode, json_error, json_response, normalize_email,
    now_epoch_secs, now_iso, public_base_url, read_secret,
};
use crate::types::UserPermissions;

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

// Provider descriptions may include sensitive request data. Only report known errors.
fn token_error(body: &str, has_secret: bool) -> (&'static str, &'static str) {
    let error = serde_json::from_str::<serde_json::Value>(body).ok();
    match error.as_ref().and_then(|v| v["error"].as_str()) {
        Some("invalid_client") if !has_secret => (
            "oidc_client_secret_missing",
            "The identity provider requires a client secret. Check the OIDC secret binding.",
        ),
        Some("invalid_client") | Some("unauthorized_client") => (
            "oidc_client_rejected",
            "The identity provider rejected this application's credentials or permissions.",
        ),
        Some("invalid_grant") => (
            "oidc_grant_rejected",
            "The sign-in code was rejected. Start a new sign-in from the login page.",
        ),
        Some("invalid_request") => (
            "oidc_request_rejected",
            "The identity provider rejected the token request. Check the callback configuration.",
        ),
        _ => ("token_exchange_failed", "Failed to exchange OIDC code."),
    }
}

#[derive(Debug, Deserialize)]
struct IdTokenClaims {
    iss: String,
    sub: String,
    email: Option<String>,
    name: Option<String>,
    preferred_username: Option<String>,
    groups: Option<Vec<String>>,
    nonce: Option<String>,
    aud: serde_json::Value,
    exp: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupGrantSpec {
    #[serde(default)]
    pub admin_orgs: Vec<String>,
    #[serde(default)]
    pub billing_orgs: Vec<String>,
    #[serde(default)]
    pub read_inputs: Vec<String>,
    #[serde(default)]
    pub draft_outputs: Vec<String>,
    #[serde(default)]
    pub publish_outputs: Vec<String>,
    #[serde(default)]
    pub subscriber_manage_outputs: Vec<String>,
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

/// Return true if any group in `claims_groups` matches `OIDC_ADMIN_GROUPS` (comma-separated).
pub fn groups_are_admin(claims_groups: &[String], admin_groups_csv: &str) -> bool {
    let wanted: Vec<String> = admin_groups_csv
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if wanted.is_empty() {
        return false;
    }
    claims_groups.iter().any(|g| {
        let gl = g.trim().to_ascii_lowercase();
        !gl.is_empty() && wanted.iter().any(|w| w == &gl)
    })
}

/// Compute the union of input/output permissions granted by `OIDC_GROUP_GRANTS`
/// for a user's OIDC `groups` claim against the current inputs `(id, name)` and
/// outputs `(id, slug, name)`. Output patterns match `"*"`, `id`, `slug`, or `name`.
pub fn resolve_group_grants(
    grants_json: &str,
    claims_groups: &[String],
    all_orgs: &[(String, String, String)],
    all_inputs: &[(String, String)],
    all_outputs: &[(String, String, String)],
) -> Result<UserPermissions> {
    let trimmed = grants_json.trim();
    if trimmed.is_empty() {
        return Ok(UserPermissions::default());
    }
    let grants: HashMap<String, GroupGrantSpec> = serde_json::from_str(trimmed)
        .map_err(|e| Error::from(format!("Invalid OIDC_GROUP_GRANTS JSON: {e}")))?;

    let matched_specs: Vec<&GroupGrantSpec> = grants
        .iter()
        .filter(|(group_name, _)| {
            let g_norm = group_name.trim();
            !g_norm.is_empty()
                && claims_groups
                    .iter()
                    .any(|cg| cg.trim().eq_ignore_ascii_case(g_norm))
        })
        .map(|(_, spec)| spec)
        .collect();

    let mut perms = UserPermissions::default();
    if matched_specs.is_empty() {
        return Ok(perms);
    }

    let matches_triplet = |patterns: &[String], id: &str, slug: &str, name: &str| -> bool {
        patterns
            .iter()
            .any(|p| p.trim() == "*" || p == id || p == slug || p == name)
    };

    for (id, slug, name) in all_orgs {
        if matched_specs
            .iter()
            .any(|spec| matches_triplet(&spec.admin_orgs, id, slug, name))
        {
            perms.org_admin_ids.push(id.clone());
        }
        if matched_specs
            .iter()
            .any(|spec| matches_triplet(&spec.billing_orgs, id, slug, name))
        {
            perms.org_billing_ids.push(id.clone());
        }
    }

    for (id, name) in all_inputs {
        if matched_specs.iter().any(|spec| {
            spec.read_inputs
                .iter()
                .any(|p| p.trim() == "*" || p == id || p == name)
        }) {
            perms.input_read_ids.push(id.clone());
        }
    }

    for (id, slug, name) in all_outputs {
        if matched_specs
            .iter()
            .any(|spec| matches_triplet(&spec.draft_outputs, id, slug, name))
        {
            perms.output_draft_ids.push(id.clone());
        }
        if matched_specs
            .iter()
            .any(|spec| matches_triplet(&spec.publish_outputs, id, slug, name))
        {
            perms.output_publish_ids.push(id.clone());
        }
        if matched_specs
            .iter()
            .any(|spec| matches_triplet(&spec.subscriber_manage_outputs, id, slug, name))
        {
            perms.subscriber_manage_ids.push(id.clone());
        }
    }

    Ok(perms)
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

fn requires_client_secret(env: &Env) -> bool {
    env_opt(env, "OIDC_REQUIRE_CLIENT_SECRET").as_deref() == Some("1")
}

fn missing_client_secret() -> Result<Response> {
    json_error(
        "oidc_client_secret_missing",
        "The OIDC client secret is missing.",
        503,
    )
}

fn unavailable_client_secret() -> Result<Response> {
    json_error(
        "oidc_client_secret_unavailable",
        "The OIDC client secret could not be read.",
        503,
    )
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
    // Fail before redirecting to the provider if a confidential client cannot sign in.
    if requires_client_secret(&env) {
        match read_secret(&env, "OIDC_CLIENT_SECRET").await {
            Ok(Some(_)) => {}
            Ok(None) => return missing_client_secret(),
            Err(_) => return unavailable_client_secret(),
        }
    }
    let scopes =
        env_opt(&env, "OIDC_SCOPES").unwrap_or_else(|| "openid email profile groups".to_string());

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
    let client_secret = match read_secret(&env, "OIDC_CLIENT_SECRET").await {
        Ok(None) if requires_client_secret(&env) => return missing_client_secret(),
        Ok(secret) => secret,
        Err(_) => return unavailable_client_secret(),
    };
    let discovery = fetch_discovery(&issuer).await?;

    let cb = redirect_uri(&env, &req);
    let mut form_body = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        urlencoding::encode(&code),
        urlencoding::encode(&cb),
        urlencoding::encode(&client_id),
        urlencoding::encode(&pkce_verifier),
    );
    if let Some(secret) = &client_secret {
        form_body.push_str("&client_secret=");
        form_body.push_str(&urlencoding::encode(secret));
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
        let err_body = token_resp.text().await.unwrap_or_default();
        let (error, message) = token_error(&err_body, client_secret.is_some());
        console_log!(
            "OIDC token exchange failed: {} {}",
            token_resp.status_code(),
            error
        );
        return json_error(error, message, 502);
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
    let groups = claims.groups.unwrap_or_default();

    let user_id = upsert_oidc_user(&db, &claims.sub, &email, name.as_deref()).await?;
    apply_group_grants(&env, &db, &user_id, &email, &groups).await?;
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
    db: &D1Database,
    sub: &str,
    email: &str,
    name: Option<&str>,
) -> Result<String> {
    let now = now_iso();
    let existing = db
        .prepare("SELECT id FROM users WHERE oidc_sub = ? OR email = ? COLLATE NOCASE LIMIT 1")
        .bind(&[sub.into(), email.into()])?
        .first::<serde_json::Value>(None)
        .await?;

    if let Some(row) = existing {
        let id = row_str(&row, "id");
        db.prepare(
            "UPDATE users SET oidc_sub = ?, email = ?, name = COALESCE(?, name), updated_at = ? WHERE id = ?",
        )
        .bind(&[
            sub.into(),
            email.into(),
            js_opt_str(name),
            now.into(),
            id.clone().into(),
        ])?
        .run()
        .await?;
        return Ok(id);
    }

    let id = generate_id();
    db.prepare(
        "INSERT INTO users (id, oidc_sub, email, name, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        sub.into(),
        email.into(),
        js_opt_str(name),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;
    Ok(id)
}

async fn apply_group_grants(
    env: &Env,
    db: &D1Database,
    user_id: &str,
    email: &str,
    claims_groups: &[String],
) -> Result<()> {
    let now = now_iso();
    let is_bootstrap_admin = email_is_admin(env, email)
        || env_opt(env, "OIDC_ADMIN_GROUPS")
            .is_some_and(|raw| groups_are_admin(claims_groups, &raw));
    let total_users = count_query(db, "SELECT COUNT(*) AS cnt FROM users", &[]).await?;
    let first_user_bootstrap = env_opt(env, "OIDC_ADMIN_EMAILS").is_none()
        && env_opt(env, "OIDC_ADMIN_GROUPS").is_none()
        && total_users <= 1;

    if is_bootstrap_admin || first_user_bootstrap {
        let _ =
            crate::auth::session::ensure_default_org(db, &crate::helpers::app_name(env)).await?;
        let org_rows = db
            .prepare("SELECT id FROM orgs")
            .all()
            .await?
            .results::<serde_json::Value>()?;
        for row in &org_rows {
            let oid = row_str(row, "id");
            if !oid.is_empty() {
                db.prepare(
                    "INSERT INTO org_permissions (user_id, org_id, can_admin, can_billing, created_at, updated_at)
                     VALUES (?, ?, 1, 1, ?, ?)
                     ON CONFLICT(user_id, org_id) DO UPDATE SET
                         can_admin = 1, can_billing = 1, updated_at = excluded.updated_at",
                )
                .bind(&[
                    user_id.into(),
                    oid.into(),
                    now.as_str().into(),
                    now.as_str().into(),
                ])?
                .run()
                .await?;
            }
        }
    }

    let Some(grants_json) = env_opt(env, "OIDC_GROUP_GRANTS") else {
        return Ok(());
    };

    let org_rows = db
        .prepare("SELECT id, slug, name FROM orgs")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let all_orgs: Vec<(String, String, String)> = org_rows
        .iter()
        .map(|r| (row_str(r, "id"), row_str(r, "slug"), row_str(r, "name")))
        .filter(|(id, _, _)| !id.is_empty())
        .collect();

    let input_rows = db
        .prepare("SELECT id, name FROM inputs")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let all_inputs: Vec<(String, String)> = input_rows
        .iter()
        .map(|r| (row_str(r, "id"), row_str(r, "name")))
        .filter(|(id, _)| !id.is_empty())
        .collect();

    let output_rows = db
        .prepare("SELECT id, slug, name FROM outputs")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let all_outputs: Vec<(String, String, String)> = output_rows
        .iter()
        .map(|r| (row_str(r, "id"), row_str(r, "slug"), row_str(r, "name")))
        .filter(|(id, _, _)| !id.is_empty())
        .collect();

    let perms = resolve_group_grants(
        &grants_json,
        claims_groups,
        &all_orgs,
        &all_inputs,
        &all_outputs,
    )?;

    let mut org_ids: Vec<String> = perms.org_admin_ids.clone();
    for oid in &perms.org_billing_ids {
        if !org_ids.iter().any(|x| x == oid) {
            org_ids.push(oid.clone());
        }
    }
    for oid in &org_ids {
        let can_admin = perms.org_admin_ids.iter().any(|x| x == oid);
        let can_billing = can_admin || perms.org_billing_ids.iter().any(|x| x == oid);
        db.prepare(
            "INSERT INTO org_permissions (user_id, org_id, can_admin, can_billing, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id, org_id) DO UPDATE SET
                 can_admin = MAX(org_permissions.can_admin, excluded.can_admin),
                 can_billing = MAX(org_permissions.can_billing, excluded.can_billing),
                 updated_at = excluded.updated_at",
        )
        .bind(&[
            user_id.into(),
            oid.as_str().into(),
            js_bool(can_admin),
            js_bool(can_billing),
            now.as_str().into(),
            now.as_str().into(),
        ])?
        .run()
        .await?;
    }

    for input_id in &perms.input_read_ids {
        db.prepare(
            "INSERT INTO input_permissions (user_id, input_id, can_read) VALUES (?, ?, 1) \
             ON CONFLICT(user_id, input_id) DO UPDATE SET can_read = 1",
        )
        .bind(&[user_id.into(), input_id.clone().into()])?
        .run()
        .await?;
    }

    let mut output_ids: Vec<String> = perms.output_draft_ids.clone();
    for oid in perms
        .output_publish_ids
        .iter()
        .chain(perms.subscriber_manage_ids.iter())
    {
        if !output_ids.iter().any(|existing| existing == oid) {
            output_ids.push(oid.clone());
        }
    }
    for oid in &output_ids {
        let can_draft = perms.output_draft_ids.iter().any(|x| x == oid);
        let can_publish = perms.output_publish_ids.iter().any(|x| x == oid);
        let can_manage = perms.subscriber_manage_ids.iter().any(|x| x == oid);
        db.prepare(
            "INSERT INTO output_permissions (user_id, output_id, can_draft, can_publish, can_manage_subscribers) VALUES (?, ?, ?, ?, ?) \
             ON CONFLICT(user_id, output_id) DO UPDATE SET \
             can_draft = MAX(output_permissions.can_draft, excluded.can_draft), \
             can_publish = MAX(output_permissions.can_publish, excluded.can_publish), \
             can_manage_subscribers = MAX(output_permissions.can_manage_subscribers, excluded.can_manage_subscribers)",
        )
        .bind(&[
            user_id.into(),
            oid.clone().into(),
            js_bool(can_draft),
            js_bool(can_publish),
            js_bool(can_manage),
        ])?
        .run()
        .await?;
    }

    Ok(())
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
    let grant_admin = body
        .get("role")
        .and_then(|v| v.as_str())
        .map(|r| matches!(r, "admin" | "owner"))
        .unwrap_or(true);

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
            db.prepare("UPDATE users SET name = COALESCE(?, name), updated_at = ? WHERE id = ?")
                .bind(&[
                    js_opt_str(name.as_deref()),
                    now.as_str().into(),
                    id.clone().into(),
                ])?
                .run()
                .await?;
            id
        }
        None => {
            let id = generate_id();
            db.prepare(
                "INSERT INTO users (id, oidc_sub, email, name, created_at, updated_at) VALUES (?, NULL, ?, ?, ?, ?)",
            )
            .bind(&[
                id.clone().into(),
                email.clone().into(),
                js_opt_str(name.as_deref()),
                now.as_str().into(),
                now.as_str().into(),
            ])?
            .run()
            .await?;
            id
        }
    };

    if grant_admin {
        let org_id = crate::auth::session::ensure_default_org(&db, "Dev Org").await?;
        db.prepare(
            "INSERT INTO org_permissions (user_id, org_id, can_admin, can_billing, created_at, updated_at)
             VALUES (?, ?, 1, 1, ?, ?)
             ON CONFLICT(user_id, org_id) DO UPDATE SET can_admin = 1, can_billing = 1, updated_at = excluded.updated_at",
        )
        .bind(&[
            user_id.as_str().into(),
            org_id.into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?
        .run()
        .await?;
    }

    let cookie = create_session(&req, &db, &user_id).await?;
    let mut resp = json_response(
        &serde_json::json!({
            "ok": true,
            "userId": user_id,
            "email": email,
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
    fn token_errors_distinguish_missing_credentials_and_rejected_grants() {
        let client = r#"{"error":"invalid_client","error_description":"sensitive"}"#;
        assert_eq!(token_error(client, false).0, "oidc_client_secret_missing");
        assert_eq!(token_error(client, true).0, "oidc_client_rejected");
        assert_eq!(
            token_error(r#"{"error":"invalid_grant"}"#, true).0,
            "oidc_grant_rejected"
        );
        assert_eq!(token_error("sensitive", true).0, "token_exchange_failed");
        assert!(!token_error(client, true).1.contains("sensitive"));
    }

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

    #[test]
    fn groups_are_admin_matches_case_insensitively() {
        let claims = vec!["readers".to_string(), "Admins".to_string()];
        assert!(groups_are_admin(&claims, "gossipgirl-admins, admins"));
        assert!(!groups_are_admin(&claims, "editors, publishers"));
        assert!(!groups_are_admin(&claims, " , "));
        assert!(!groups_are_admin(&[], "admins"));
    }

    #[test]
    fn resolve_group_grants_handles_exact_wildcard_and_union() {
        let inputs = vec![
            ("in-1".to_string(), "Blog".to_string()),
            ("in-2".to_string(), "Events".to_string()),
        ];
        let outputs = vec![
            (
                "out-1".to_string(),
                "lila-events".to_string(),
                "Events".to_string(),
            ),
            (
                "out-2".to_string(),
                "shakthi-events".to_string(),
                "Events".to_string(),
            ),
        ];
        let grants_json = r#"{
            "writers": {
                "readInputs": ["Blog"],
                "draftOutputs": ["lila-events"],
                "subscriberManageOutputs": ["out-1"]
            },
            "publishers": {
                "readInputs": ["*"],
                "publishOutputs": ["shakthi-events"]
            }
        }"#;

        let orgs = vec![("org-1".to_string(), "lila".to_string(), "Lila".to_string())];
        // Single group matching by slug/id even when display names collide
        let p_writer = resolve_group_grants(
            grants_json,
            &["writers".to_string()],
            &orgs,
            &inputs,
            &outputs,
        )
        .unwrap();
        assert_eq!(p_writer.input_read_ids, vec!["in-1"]);
        assert_eq!(p_writer.output_draft_ids, vec!["out-1"]);
        assert_eq!(p_writer.subscriber_manage_ids, vec!["out-1"]);
        assert!(p_writer.output_publish_ids.is_empty());

        // Single group with wildcard
        let p_pub = resolve_group_grants(
            grants_json,
            &["Publishers".to_string()],
            &orgs,
            &inputs,
            &outputs,
        )
        .unwrap();
        assert_eq!(p_pub.input_read_ids, vec!["in-1", "in-2"]);
        assert!(p_pub.output_draft_ids.is_empty());
        assert_eq!(p_pub.output_publish_ids, vec!["out-2"]);

        // Union of multiple groups (deduplicated)
        let p_both = resolve_group_grants(
            grants_json,
            &["writers".to_string(), "publishers".to_string()],
            &orgs,
            &inputs,
            &outputs,
        )
        .unwrap();
        assert_eq!(p_both.input_read_ids, vec!["in-1", "in-2"]);
        assert_eq!(p_both.output_draft_ids, vec!["out-1"]);
        assert_eq!(p_both.output_publish_ids, vec!["out-2"]);

        // Unmatched groups yield empty grants
        let p_none = resolve_group_grants(
            grants_json,
            &["guests".to_string()],
            &orgs,
            &inputs,
            &outputs,
        )
        .unwrap();
        assert_eq!(p_none, UserPermissions::default());
    }

    #[test]
    fn id_token_claims_accepts_groups_array_or_omitted() {
        let with_groups: IdTokenClaims = serde_json::from_value(serde_json::json!({
            "iss": "https://auth.example.com",
            "sub": "user-1",
            "email": "user@example.com",
            "groups": ["writers", "admins"],
            "aud": "client-1",
            "exp": 9999999999_i64
        }))
        .unwrap();
        assert_eq!(
            with_groups.groups,
            Some(vec!["writers".to_string(), "admins".to_string()])
        );

        let without_groups: IdTokenClaims = serde_json::from_value(serde_json::json!({
            "iss": "https://auth.example.com",
            "sub": "user-1",
            "aud": "client-1",
            "exp": 9999999999_i64
        }))
        .unwrap();
        assert_eq!(without_groups.groups, None);
    }
}

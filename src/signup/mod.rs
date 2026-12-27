//! Public double opt-in signup endpoint (`/api/site-subscription`) and
//! signed subscriber routes (`/subscription/{optin,unsub,manage}/:token`).

use serde::Serialize;
use worker::*;

use crate::crypto::{sign_token, signing_secret, verify_token, TokenPurpose};
use crate::db::{check_rate_limit, row_bool, row_opt_str, row_str};
use crate::email::render::{
    markdown_to_html, wrap_html_branded, wrap_text, EmailBranding, EmailFooter,
};
use crate::email::{format_from, send_via_email_account, OutboundEmail};
use crate::helpers::{
    app_name, env_opt, escape_html, generate_id, json_error, json_response, normalize_email,
    now_epoch_secs, now_iso, public_base_url, secret_async, sha256_hex,
};

const OPTIN_TTL_SECS: i64 = 72 * 60 * 60;
const MANAGE_TTL_SECS: i64 = 30 * 24 * 60 * 60;

/// Parsed fields accepted by `POST /api/site-subscription`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedSignupInput {
    pub email: String,
    pub name: String,
    pub list_ids: Vec<String>,
    pub turnstile_token: Option<String>,
    pub honeypot_tripped: bool,
}

/// Check whether an HTTP `Origin` header is allowed by `SIGNUP_DOMAINS`.
/// When `SIGNUP_DOMAINS` is empty or unset, cross-origin access is denied.
pub fn origin_allowed(origin: &str, allowed_domains_csv: &str) -> bool {
    let origin_host = extract_origin_host(origin);
    let Some(host) = origin_host else {
        return false;
    };
    allowed_domains_csv.split(',').any(|entry| {
        let trimmed = entry.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            return false;
        }
        let pattern = extract_origin_host(&trimmed).unwrap_or(trimmed);
        if let Some(suffix) = pattern.strip_prefix("*.") {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        } else {
            host == pattern
        }
    })
}

fn extract_origin_host(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    let without_scheme = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let host_port = without_scheme.split('/').next()?;
    let host = host_port.split(':').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// Parse and validate signup fields from JSON key-value representations or form pairs.
pub fn parse_signup_json(
    v: &serde_json::Value,
) -> std::result::Result<ParsedSignupInput, &'static str> {
    let email_raw = v.get("email").and_then(|x| x.as_str()).unwrap_or("");
    let email = normalize_email(email_raw).ok_or("Please provide a valid email address.")?;
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    let mut list_ids = Vec::new();
    if let Some(single) = v.get("list").and_then(|x| x.as_str()) {
        push_list_ids(&mut list_ids, single);
    }
    if let Some(single) = v.get("l").and_then(|x| x.as_str()) {
        push_list_ids(&mut list_ids, single);
    }
    if let Some(arr) = v.get("l").and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                push_list_ids(&mut list_ids, s);
            }
        }
    }
    match v.get("lists") {
        Some(serde_json::Value::Array(arr)) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    push_list_ids(&mut list_ids, s);
                }
            }
        }
        Some(serde_json::Value::String(s)) => push_list_ids(&mut list_ids, s),
        _ => {}
    }

    let honeypot_tripped = v
        .get("website")
        .and_then(|x| x.as_str())
        .is_some_and(|s| !s.trim().is_empty())
        || v.get("nonce")
            .and_then(|x| x.as_str())
            .is_some_and(|s| !s.trim().is_empty());

    let turnstile_token = v
        .get("cf-turnstile-response")
        .or_else(|| v.get("turnstileToken"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    Ok(ParsedSignupInput {
        email,
        name,
        list_ids,
        turnstile_token,
        honeypot_tripped,
    })
}

/// Parse signup fields from URL-encoded or multipart form key/value pairs.
pub fn parse_signup_pairs(
    pairs: &[(String, String)],
) -> std::result::Result<ParsedSignupInput, &'static str> {
    let mut email_raw = String::new();
    let mut name = String::new();
    let mut list_ids = Vec::new();
    let mut turnstile_token = None;
    let mut honeypot_tripped = false;

    for (k, v) in pairs {
        match k.as_str() {
            "email" => email_raw = v.clone(),
            "name" => name = v.trim().to_string(),
            "l" | "list" | "lists" => push_list_ids(&mut list_ids, v),
            "cf-turnstile-response" | "turnstileToken" => {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    turnstile_token = Some(trimmed.to_string());
                }
            }
            "website" | "nonce" if !v.trim().is_empty() => {
                honeypot_tripped = true;
            }
            _ => {}
        }
    }

    let email = normalize_email(&email_raw).ok_or("Please provide a valid email address.")?;

    Ok(ParsedSignupInput {
        email,
        name,
        list_ids,
        turnstile_token,
        honeypot_tripped,
    })
}

fn push_list_ids(out: &mut Vec<String>, raw: &str) {
    for part in raw.split(',') {
        let trimmed = part.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
}

fn apply_cors_headers(resp: &mut Response, req: &Request, env: &Env) -> Result<bool> {
    let Some(origin) = req.headers().get("Origin").ok().flatten() else {
        return Ok(true);
    };
    let allowed = env_opt(env, "SIGNUP_DOMAINS").unwrap_or_default();
    if origin_allowed(&origin, &allowed) {
        let headers = resp.headers_mut();
        headers.set("Access-Control-Allow-Origin", &origin)?;
        headers.set("Access-Control-Allow-Methods", "GET, POST, OPTIONS")?;
        headers.set("Access-Control-Allow-Headers", "Content-Type")?;
        headers.set("Vary", "Origin")?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Dispatch `GET`/`POST`/`OPTIONS /api/site-subscription`.
pub async fn handle_site_subscription(req: Request, env: Env) -> Result<Response> {
    let method = req.method();
    if let Some(origin) = req.headers().get("Origin").ok().flatten() {
        let allowed = env_opt(&env, "SIGNUP_DOMAINS").unwrap_or_default();
        if !origin_allowed(&origin, &allowed) {
            return json_error("origin_forbidden", "Origin is not permitted.", 403);
        }
    }

    let mut resp = match method {
        Method::Options => Response::empty()?.with_status(204),
        Method::Get => handle_get_lists(&env).await?,
        Method::Post => handle_post_signup(req.clone()?, &env).await?,
        _ => json_error("method_not_allowed", "Method not allowed.", 405)?,
    };
    let _ = apply_cors_headers(&mut resp, &req, &env)?;
    Ok(resp)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicOutputInfo {
    id: String,
    name: String,
    slug: String,
    description: String,
}

async fn handle_get_lists(env: &Env) -> Result<Response> {
    let db = env.d1("DB")?;
    let rows = db
        .prepare("SELECT id, name, slug, description FROM outputs WHERE public_signup = 1 ORDER BY name ASC")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let outputs: Vec<PublicOutputInfo> = rows
        .iter()
        .map(|r| PublicOutputInfo {
            id: row_str(r, "id"),
            name: row_str(r, "name"),
            slug: row_str(r, "slug"),
            description: row_str(r, "description"),
        })
        .collect();

    let site_key = env_opt(env, "TURNSTILE_SITE_KEY");
    json_response(
        &serde_json::json!({
            "appName": app_name(env),
            "outputs": outputs,
            "turnstileSiteKey": site_key,
            "sitekey": site_key,
        }),
        200,
    )
}

async fn read_signup_input(
    mut req: Request,
) -> std::result::Result<ParsedSignupInput, &'static str> {
    let ct = req
        .headers()
        .get("Content-Type")
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_ascii_lowercase();

    if ct.contains("application/json") {
        let json: serde_json::Value = req.json().await.map_err(|_| "Invalid JSON body.")?;
        return parse_signup_json(&json);
    }
    if ct.contains("multipart/form-data") {
        let form = req.form_data().await.map_err(|_| "Invalid form data.")?;
        let mut pairs = Vec::new();
        for key in [
            "email",
            "name",
            "l",
            "list",
            "lists",
            "cf-turnstile-response",
            "turnstileToken",
            "website",
            "nonce",
        ] {
            if let Some(entries) = form.get_all(key) {
                for entry in entries {
                    if let FormEntry::Field(val) = entry {
                        pairs.push((key.to_string(), val));
                    }
                }
            }
        }
        return parse_signup_pairs(&pairs);
    }

    let body = req
        .text()
        .await
        .map_err(|_| "Could not read request body.")?;
    let pairs: Vec<(String, String)> = form_urlencoded_pairs(&body);
    parse_signup_pairs(&pairs)
}

fn form_urlencoded_pairs(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let decode = |s: &str| {
            let plus_fixed = s.replace('+', " ");
            urlencoding::decode(&plus_fixed)
                .map(|c| c.into_owned())
                .unwrap_or(plus_fixed)
        };
        out.push((decode(k), decode(v)));
    }
    out
}

async fn verify_turnstile(env: &Env, token: Option<&str>, ip: &str) -> Result<bool> {
    let Some(secret) = secret_async(env, "TURNSTILE_SECRET_KEY").await else {
        return Ok(true);
    };
    let Some(token) = token.filter(|s| !s.is_empty()) else {
        return Ok(false);
    };
    let body = format!(
        "secret={}&response={}&remoteip={}",
        urlencoding::encode(&secret),
        urlencoding::encode(token),
        urlencoding::encode(ip),
    );
    let headers = Headers::new();
    headers.set("Content-Type", "application/x-www-form-urlencoded")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(body.into()));
    let req = Request::new_with_init(
        "https://challenges.cloudflare.com/turnstile/v0/siteverify",
        &init,
    )?;
    let mut resp = Fetch::Request(req).send().await?;
    let data: serde_json::Value = resp.json().await?;
    Ok(data
        .get("success")
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

async fn handle_post_signup(req: Request, env: &Env) -> Result<Response> {
    let parsed = match read_signup_input(req.clone()?).await {
        Ok(p) => p,
        Err(msg) => return json_error("invalid_request", msg, 400),
    };

    if parsed.honeypot_tripped {
        return json_response(
            &serde_json::json!({
                "ok": true,
                "message": "Thanks! Check your inbox to confirm your subscription.",
                "pendingOptIn": true,
                "outputs": [],
            }),
            200,
        );
    }

    let ip = req
        .headers()
        .get("CF-Connecting-IP")
        .ok()
        .flatten()
        .unwrap_or_else(|| "unknown".to_string());
    let db = env.d1("DB")?;
    let now_secs = now_epoch_secs();

    let ip_bucket = format!("signup:ip:{}", sha256_hex(&ip));
    if !check_rate_limit(&db, &ip_bucket, 10, 60, now_secs).await? {
        return json_error(
            "rate_limited",
            "Too many signup attempts. Please try again shortly.",
            429,
        );
    }
    let email_bucket = format!("signup:email:{}", sha256_hex(&parsed.email));
    if !check_rate_limit(&db, &email_bucket, 5, 600, now_secs).await? {
        return json_error(
            "rate_limited",
            "Too many signup attempts for this email.",
            429,
        );
    }

    if !verify_turnstile(env, parsed.turnstile_token.as_deref(), &ip).await? {
        return json_error("turnstile_failed", "Verification challenge failed.", 403);
    }

    let matched_rows = if parsed.list_ids.is_empty() {
        let origin_host = req
            .headers()
            .get("Origin")
            .ok()
            .flatten()
            .and_then(|o| extract_origin_host(&o));
        let Some(host) = origin_host else {
            return json_error(
                "invalid_lists",
                "Please select at least one list to subscribe to.",
                400,
            );
        };
        db.prepare(
            "SELECT id, tenant_id, name, slug, description, from_name, from_email, reply_to, double_optin, branding_json \
             FROM outputs WHERE public_signup = 1 AND lower(name) = ?",
        )
        .bind(&[host.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?
    } else {
        let placeholders = vec!["?"; parsed.list_ids.len()].join(", ");
        let sql = format!(
            "SELECT id, tenant_id, name, slug, description, from_name, from_email, reply_to, double_optin, branding_json \
             FROM outputs WHERE public_signup = 1 AND id IN ({placeholders})"
        );
        let params: Vec<wasm_bindgen::JsValue> = parsed
            .list_ids
            .iter()
            .map(|id| id.as_str().into())
            .collect();
        db.prepare(sql)
            .bind(&params)?
            .all()
            .await?
            .results::<serde_json::Value>()?
    };

    if matched_rows.is_empty() {
        return json_error(
            "invalid_lists",
            "None of the selected lists are open for public signup.",
            400,
        );
    }

    let tenant_id = row_str(&matched_rows[0], "tenant_id");
    let now = now_iso();
    let existing_sub = db
        .prepare(
            "SELECT id, status FROM subscribers WHERE tenant_id = ? AND email = ? COLLATE NOCASE",
        )
        .bind(&[tenant_id.as_str().into(), parsed.email.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;

    let subscriber_id = match existing_sub {
        Some(row) => {
            if row_str(&row, "status") == "blocklisted" {
                return json_response(
                    &serde_json::json!({
                        "ok": true,
                        "message": "Thanks! Check your inbox to confirm your subscription.",
                        "pendingOptIn": true,
                        "outputs": [],
                    }),
                    200,
                );
            }
            let id = row_str(&row, "id");
            if !parsed.name.is_empty() {
                db.prepare("UPDATE subscribers SET name = ?, updated_at = ? WHERE id = ?")
                    .bind(&[
                        parsed.name.clone().into(),
                        now.clone().into(),
                        id.clone().into(),
                    ])?
                    .run()
                    .await?;
            }
            id
        }
        None => {
            let id = generate_id();
            db.prepare(
                "INSERT INTO subscribers (id, tenant_id, email, name, status, attribs_json, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, 'enabled', '{}', ?, ?)",
            )
            .bind(&[
                id.clone().into(),
                tenant_id.as_str().into(),
                parsed.email.clone().into(),
                parsed.name.clone().into(),
                now.clone().into(),
                now.clone().into(),
            ])?
            .run()
            .await?;
            id
        }
    };

    let mut optin_outputs: Vec<(String, String)> = Vec::new();
    let mut confirmed_outputs: Vec<(String, String)> = Vec::new();
    let mut response_outputs = Vec::new();

    for row in &matched_rows {
        let oid = row_str(row, "id");
        let oname = row_str(row, "name");
        let needs_optin = row_bool(row, "double_optin");
        response_outputs.push(serde_json::json!({ "id": oid, "name": oname }));

        let cur = db
            .prepare("SELECT status FROM subscriptions WHERE subscriber_id = ? AND output_id = ?")
            .bind(&[subscriber_id.clone().into(), oid.clone().into()])?
            .first::<serde_json::Value>(None)
            .await?;
        let already_confirmed = cur
            .as_ref()
            .is_some_and(|r| row_str(r, "status") == "confirmed");

        if already_confirmed {
            confirmed_outputs.push((oid, oname));
            continue;
        }

        if needs_optin {
            db.prepare(
                "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at) \
                 VALUES (?, ?, 'unconfirmed', NULL, NULL, ?, ?) \
                 ON CONFLICT(subscriber_id, output_id) DO UPDATE SET status = 'unconfirmed', updated_at = excluded.updated_at",
            )
            .bind(&[subscriber_id.clone().into(), oid.clone().into(), now.clone().into(), now.clone().into()])?
            .run()
            .await?;
            optin_outputs.push((oid, oname));
        } else {
            db.prepare(
                "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at) \
                 VALUES (?, ?, 'confirmed', ?, NULL, ?, ?) \
                 ON CONFLICT(subscriber_id, output_id) DO UPDATE SET status = 'confirmed', confirmed_at = excluded.confirmed_at, unsubscribed_at = NULL, updated_at = excluded.updated_at",
            )
            .bind(&[subscriber_id.clone().into(), oid.clone().into(), now.clone().into(), now.clone().into(), now.clone().into()])?
            .run()
            .await?;
            confirmed_outputs.push((oid, oname));
        }
    }

    let pending_optin = !optin_outputs.is_empty();
    if pending_optin {
        let first = &matched_rows[0];
        let from_name = row_str(first, "from_name");
        let from_email = row_str(first, "from_email");
        let reply_to = first
            .get("reply_to")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let output_ids: Vec<String> = optin_outputs.iter().map(|(id, _)| id.clone()).collect();
        let output_names: Vec<String> = optin_outputs.iter().map(|(_, n)| n.clone()).collect();
        let secret = signing_secret(env).await?;
        let token = sign_token(
            &secret,
            TokenPurpose::Optin,
            &subscriber_id,
            &output_ids,
            now_secs + OPTIN_TTL_SECS,
        )?;
        let base = public_base_url(env, Some(&req));
        let confirm_url = format!("{base}/subscription/optin/{token}");
        let list_summary = output_names.join(", ");
        let bullets = output_names
            .iter()
            .map(|n| format!("- {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let md = format!(
            "Please confirm your subscription to:\n\n{bullets}\n\n[Confirm subscription]({confirm_url})\n\nIf you did not request this, you can safely ignore this email."
        );
        let fallback_brand = if from_name.trim().is_empty() {
            app_name(env)
        } else {
            from_name.clone()
        };
        let logo = env_opt(env, "LOGO_URL");
        let branding = EmailBranding::from_json(
            first.get("branding_json").and_then(|v| v.as_str()),
            &fallback_brand,
            logo.as_deref(),
        );
        let footer = EmailFooter {
            list_name: &list_summary,
            unsubscribe_url: None,
            manage_url: None,
        };
        let html = wrap_html_branded(
            &format!("Confirm your subscription to {list_summary}"),
            &branding,
            &markdown_to_html(&md),
            &footer,
        );
        let text = wrap_text(&md, &footer);
        let outbound = OutboundEmail {
            from: format_from(&from_name, &from_email)?,
            to: parsed.email.clone(),
            subject: format!("Confirm your subscription to {list_summary}"),
            text: Some(text),
            html: Some(html),
            reply_to,
            headers: vec![("Auto-Submitted".to_string(), "auto-generated".to_string())],
        };
        let first_oid = row_str(first, "id");
        let acct = db
            .prepare(
                "SELECT a.provider, a.config_json, a.secret_encrypted
                 FROM output_accounts oa
                 JOIN accounts a ON a.id = oa.account_id
                 WHERE oa.output_id = ? AND oa.channel = 'email' AND a.enabled = 1
                 LIMIT 1",
            )
            .bind(&[first_oid.into()])?
            .first::<serde_json::Value>(None)
            .await?;
        let acct_cfg: serde_json::Value = acct
            .as_ref()
            .and_then(|r| row_opt_str(r, "config_json"))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        send_via_email_account(
            env,
            acct.as_ref()
                .and_then(|r| row_opt_str(r, "provider"))
                .as_deref(),
            &acct_cfg,
            acct.as_ref()
                .and_then(|r| row_opt_str(r, "secret_encrypted"))
                .as_deref(),
            &outbound,
        )
        .await?;
    }

    let message = if pending_optin {
        "Thanks! Check your inbox to confirm your subscription."
    } else {
        "You are subscribed!"
    };

    json_response(
        &serde_json::json!({
            "ok": true,
            "message": message,
            "pendingOptIn": pending_optin,
            "outputs": response_outputs,
        }),
        200,
    )
}

/// Dispatch public `/subscription/{optin,unsub,manage}/:token` routes.
pub async fn handle_public_subscription(req: Request, env: Env, path: &str) -> Result<Response> {
    let method = req.method();
    if let Some(token) = path.strip_prefix("/subscription/optin/") {
        return handle_optin(env, token, method).await;
    }
    if let Some(token) = path.strip_prefix("/subscription/unsub/") {
        return handle_unsub(req, env, token, method).await;
    }
    if let Some(token) = path.strip_prefix("/subscription/manage/") {
        return handle_manage(req, env, token, method).await;
    }
    html_page(
        &app_name(&env),
        "Not found",
        "<p>Subscription link not found.</p>",
        404,
    )
}

async fn handle_optin(env: Env, token: &str, method: Method) -> Result<Response> {
    let brand = app_name(&env);
    let secret = signing_secret(&env).await?;
    let Some(payload) = verify_token(&secret, token, TokenPurpose::Optin, now_epoch_secs()) else {
        return html_page(
            &brand,
            "Link expired",
            "<p>This confirmation link is invalid or has expired.</p>",
            400,
        );
    };

    let db = env.d1("DB")?;
    let names = load_output_names(&db, &payload.output_ids).await?;
    let list_html = names
        .iter()
        .map(|n| format!("<li>{}</li>", escape_html(n)))
        .collect::<Vec<_>>()
        .join("");

    if method == Method::Get {
        let body = format!(
            "<p>Confirm your subscription to:</p><ul>{list_html}</ul>\
             <form method=\"post\"><button type=\"submit\" style=\"padding:10px 18px;border:0;border-radius:8px;background:#1b1d21;color:#fff;font-size:15px;cursor:pointer;\">Confirm subscription</button></form>"
        );
        return html_page(&brand, "Confirm subscription", &body, 200);
    }

    if method == Method::Post {
        let now = now_iso();
        for oid in &payload.output_ids {
            db.prepare(
                "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at) \
                 VALUES (?, ?, 'confirmed', ?, NULL, ?, ?) \
                 ON CONFLICT(subscriber_id, output_id) DO UPDATE SET status = 'confirmed', confirmed_at = excluded.confirmed_at, unsubscribed_at = NULL, updated_at = excluded.updated_at",
            )
            .bind(&[
                payload.subscriber_id.clone().into(),
                oid.clone().into(),
                now.clone().into(),
                now.clone().into(),
                now.clone().into(),
            ])?
            .run()
            .await?;
        }
        let manage_tok = sign_token(
            &secret,
            TokenPurpose::Manage,
            &payload.subscriber_id,
            &payload.output_ids,
            now_epoch_secs() + MANAGE_TTL_SECS,
        )?;
        let body = format!(
            "<p>Your subscription is confirmed for:</p><ul>{list_html}</ul>\
             <p><a href=\"/subscription/manage/{}\">Manage preferences</a></p>",
            escape_html(&manage_tok)
        );
        return html_page(&brand, "Subscription confirmed", &body, 200);
    }

    html_page(
        &brand,
        "Method not allowed",
        "<p>Unsupported method.</p>",
        405,
    )
}

async fn handle_unsub(mut req: Request, env: Env, token: &str, method: Method) -> Result<Response> {
    let brand = app_name(&env);
    let secret = signing_secret(&env).await?;
    let Some(payload) = verify_token(&secret, token, TokenPurpose::Unsub, now_epoch_secs()) else {
        return html_page(
            &brand,
            "Invalid link",
            "<p>This unsubscribe link is invalid or has expired.</p>",
            400,
        );
    };

    let db = env.d1("DB")?;
    let names = load_output_names(&db, &payload.output_ids).await?;
    let list_html = names
        .iter()
        .map(|n| format!("<li>{}</li>", escape_html(n)))
        .collect::<Vec<_>>()
        .join("");

    if method == Method::Get {
        let body = format!(
            "<p>Unsubscribe from:</p><ul>{list_html}</ul>\
             <form method=\"post\"><button type=\"submit\" style=\"padding:10px 18px;border:0;border-radius:8px;background:#8f2424;color:#fff;font-size:15px;cursor:pointer;\">Confirm unsubscribe</button></form>"
        );
        return html_page(&brand, "Unsubscribe", &body, 200);
    }

    if method == Method::Post {
        let raw_body = req.text().await.unwrap_or_default();
        let is_one_click = raw_body.trim() == "List-Unsubscribe=One-Click";
        let now = now_iso();
        for oid in &payload.output_ids {
            db.prepare(
                "UPDATE subscriptions SET status = 'unsubscribed', unsubscribed_at = ?, updated_at = ? \
                 WHERE subscriber_id = ? AND output_id = ?",
            )
            .bind(&[
                now.clone().into(),
                now.clone().into(),
                payload.subscriber_id.clone().into(),
                oid.clone().into(),
            ])?
            .run()
            .await?;
        }
        if is_one_click {
            return Response::ok("Unsubscribed");
        }
        let body = format!("<p>You have been unsubscribed from:</p><ul>{list_html}</ul>");
        return html_page(&brand, "Unsubscribed", &body, 200);
    }

    html_page(
        &brand,
        "Method not allowed",
        "<p>Unsupported method.</p>",
        405,
    )
}

async fn handle_manage(
    mut req: Request,
    env: Env,
    token: &str,
    method: Method,
) -> Result<Response> {
    let brand = app_name(&env);
    let secret = signing_secret(&env).await?;
    let Some(payload) = verify_token(&secret, token, TokenPurpose::Manage, now_epoch_secs()) else {
        return html_page(
            &brand,
            "Invalid link",
            "<p>This preferences link is invalid or has expired.</p>",
            400,
        );
    };

    let db = env.d1("DB")?;
    let subscriber = db
        .prepare("SELECT tenant_id, email, name FROM subscribers WHERE id = ?")
        .bind(&[payload.subscriber_id.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(subscriber) = subscriber else {
        return html_page(
            &brand,
            "Not found",
            "<p>Subscriber record not found.</p>",
            404,
        );
    };

    let sub_tenant_id = row_str(&subscriber, "tenant_id");
    let all_outputs = db
        .prepare(
            "SELECT o.id, o.name, o.description, s.status \
             FROM outputs o \
             LEFT JOIN subscriptions s ON s.output_id = o.id AND s.subscriber_id = ? \
             WHERE o.tenant_id = ? AND (o.public_signup = 1 OR s.subscriber_id IS NOT NULL) \
             ORDER BY o.name ASC",
        )
        .bind(&[payload.subscriber_id.clone().into(), sub_tenant_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    if method == Method::Post {
        let body = req.text().await.unwrap_or_default();
        let pairs = form_urlencoded_pairs(&body);
        let new_name = pairs
            .iter()
            .find(|(k, _)| k == "name")
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default();
        let selected: Vec<String> = pairs
            .iter()
            .filter(|(k, _)| k == "l")
            .map(|(_, v)| v.trim().to_string())
            .collect();
        let now = now_iso();

        db.prepare("UPDATE subscribers SET name = ?, updated_at = ? WHERE id = ?")
            .bind(&[
                new_name.into(),
                now.clone().into(),
                payload.subscriber_id.clone().into(),
            ])?
            .run()
            .await?;

        for row in &all_outputs {
            let oid = row_str(row, "id");
            let keep = selected.iter().any(|s| s == &oid);
            if keep {
                db.prepare(
                    "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at) \
                     VALUES (?, ?, 'confirmed', ?, NULL, ?, ?) \
                     ON CONFLICT(subscriber_id, output_id) DO UPDATE SET status = 'confirmed', confirmed_at = COALESCE(subscriptions.confirmed_at, excluded.confirmed_at), unsubscribed_at = NULL, updated_at = excluded.updated_at",
                )
                .bind(&[
                    payload.subscriber_id.clone().into(),
                    oid.into(),
                    now.clone().into(),
                    now.clone().into(),
                    now.clone().into(),
                ])?
                .run()
                .await?;
            } else if !row_str(row, "status").is_empty() {
                db.prepare(
                    "UPDATE subscriptions SET status = 'unsubscribed', unsubscribed_at = ?, updated_at = ? \
                     WHERE subscriber_id = ? AND output_id = ?",
                )
                .bind(&[
                    now.clone().into(),
                    now.clone().into(),
                    payload.subscriber_id.clone().into(),
                    oid.into(),
                ])?
                .run()
                .await?;
            }
        }
        return html_page(
            &brand,
            "Preferences saved",
            "<p>Your subscription preferences have been updated.</p>",
            200,
        );
    }

    let email = row_str(&subscriber, "email");
    let name = row_str(&subscriber, "name");
    let checkboxes: String = all_outputs
        .iter()
        .map(|r| {
            let id = escape_html(&row_str(r, "id"));
            let oname = escape_html(&row_str(r, "name"));
            let desc = escape_html(&row_str(r, "description"));
            let checked = if row_str(r, "status") == "confirmed" {
                " checked"
            } else {
                ""
            };
            format!(
                "<label style=\"display:block;margin:10px 0;\"><input type=\"checkbox\" name=\"l\" value=\"{id}\"{checked}> <strong>{oname}</strong><br><span style=\"color:#5b5f66;font-size:13px;\">{desc}</span></label>"
            )
        })
        .collect();

    let body = format!(
        "<p>Preferences for <strong>{}</strong></p>\
         <form method=\"post\">\
         <label style=\"display:block;margin:12px 0;\">Name<br><input type=\"text\" name=\"name\" value=\"{}\" style=\"width:100%;padding:8px;border:1px solid #d4d0c7;border-radius:6px;\"></label>\
         {checkboxes}\
         <button type=\"submit\" style=\"margin-top:12px;padding:10px 18px;border:0;border-radius:8px;background:#1b1d21;color:#fff;font-size:15px;cursor:pointer;\">Save preferences</button>\
         </form>",
        escape_html(&email),
        escape_html(&name)
    );
    html_page(&brand, "Manage preferences", &body, 200)
}

async fn load_output_names(db: &D1Database, ids: &[String]) -> Result<Vec<String>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = vec!["?"; ids.len()].join(", ");
    let sql = format!("SELECT name FROM outputs WHERE id IN ({placeholders}) ORDER BY name ASC");
    let params: Vec<wasm_bindgen::JsValue> = ids.iter().map(|id| id.as_str().into()).collect();
    let rows = db
        .prepare(&sql)
        .bind(&params)?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    Ok(rows.iter().map(|r| row_str(r, "name")).collect())
}

fn html_page(brand: &str, heading: &str, inner_html: &str, status: u16) -> Result<Response> {
    let doc = format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{heading} — {brand}</title>
</head>
<body style="margin:0;padding:40px 16px;background:#f5f4f0;color:#1b1d21;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;line-height:1.5;">
<main style="max-width:520px;margin:0 auto;background:#ffffff;border:1px solid #e6e3dc;border-radius:12px;padding:28px;">
<p style="margin:0 0 8px;font-size:13px;font-weight:600;color:#5b5f66;">{brand}</p>
<h1 style="margin:0 0 16px;font-size:22px;">{heading}</h1>
{inner_html}
</main>
</body>
</html>"#,
        brand = escape_html(brand),
        heading = escape_html(heading),
    );
    let headers = Headers::new();
    headers.set("Content-Type", "text/html; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::ok(doc)?.with_status(status).with_headers(headers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_allowed_supports_exact_and_wildcard_domains() {
        let allowed = "example.com, *.docs.example.com, https://news.example.org";
        assert!(origin_allowed("https://example.com", allowed));
        assert!(origin_allowed("http://example.com:8080", allowed));
        assert!(origin_allowed("https://sub.docs.example.com", allowed));
        assert!(origin_allowed("https://docs.example.com", allowed));
        assert!(origin_allowed("https://news.example.org", allowed));
        assert!(!origin_allowed("https://evil.com", allowed));
        assert!(!origin_allowed("https://notexample.com", allowed));
        assert!(!origin_allowed("https://example.com", ""));
    }

    #[test]
    fn parse_signup_json_accepts_list_lists_and_l_variants() {
        let single = serde_json::json!({
            "email": "Alice@Example.com",
            "name": "Alice",
            "list": "uuid-1"
        });
        let p1 = parse_signup_json(&single).unwrap();
        assert_eq!(p1.email, "alice@example.com");
        assert_eq!(p1.list_ids, vec!["uuid-1"]);

        let multi = serde_json::json!({
            "email": "bob@example.com",
            "lists": ["uuid-1", "uuid-2", "uuid-1"]
        });
        let p2 = parse_signup_json(&multi).unwrap();
        assert_eq!(p2.list_ids, vec!["uuid-1", "uuid-2"]);

        let bad_email = serde_json::json!({ "email": "nope", "list": "uuid-1" });
        assert!(parse_signup_json(&bad_email).is_err());

        let no_list = serde_json::json!({ "email": "ok@example.com" });
        assert!(parse_signup_json(&no_list).unwrap().list_ids.is_empty());
    }

    #[test]
    fn parse_signup_pairs_supports_repeated_l_fields_and_honeypot() {
        let pairs = vec![
            ("email".to_string(), "reader@example.com".to_string()),
            ("l".to_string(), "uuid-a".to_string()),
            ("l".to_string(), "uuid-b".to_string()),
            ("cf-turnstile-response".to_string(), "tok".to_string()),
        ];
        let parsed = parse_signup_pairs(&pairs).unwrap();
        assert_eq!(parsed.list_ids, vec!["uuid-a", "uuid-b"]);
        assert_eq!(parsed.turnstile_token.as_deref(), Some("tok"));
        assert!(!parsed.honeypot_tripped);

        let bot_pairs = vec![
            ("email".to_string(), "bot@example.com".to_string()),
            ("l".to_string(), "uuid-a".to_string()),
            ("website".to_string(), "https://spam.example".to_string()),
        ];
        assert!(parse_signup_pairs(&bot_pairs).unwrap().honeypot_tripped);
    }
}

//! D1-backed hashed sessions and CSRF request-header guard.

use worker::*;

use crate::auth::rbac::Principal;
use crate::db::{js_i64, row_bool, row_i64, row_opt_str, row_str};
use crate::helpers::{
    generate_id, generate_token, json_error, now_epoch_secs, now_iso, sha256_hex, slugify,
};
use crate::types::{User, UserPermissions, UserRole};

pub const SESSION_COOKIE_NAME: &str = "gg_session";
pub const CSRF_HEADER_NAME: &str = "X-GossipGirl-Request";
pub const SESSION_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;

/// Extract a cookie value by name from the `Cookie` header.
pub fn get_cookie(req: &Request, name: &str) -> Option<String> {
    let header = req.headers().get("Cookie").ok()??;
    let prefix = format!("{name}=");
    header
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix(&prefix))
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Verify the custom CSRF header (`X-GossipGirl-Request: 1`) on state-changing API calls.
pub fn require_csrf_header(req: &Request) -> Option<Result<Response>> {
    match req.headers().get(CSRF_HEADER_NAME).ok().flatten() {
        Some(v) if v.trim() == "1" => None,
        _ => Some(json_error(
            "missing_csrf_header",
            "Missing or invalid X-GossipGirl-Request header.",
            403,
        )),
    }
}

fn cookie_secure_attr(req: &Request) -> &'static str {
    let is_https = req
        .url()
        .ok()
        .map(|u| u.scheme() == "https")
        .unwrap_or(true);
    if is_https {
        "; Secure"
    } else {
        ""
    }
}

/// Create a new opaque session token, store only its SHA-256 hash in D1,
/// and return the formatted `Set-Cookie` header value.
pub async fn create_session(req: &Request, db: &D1Database, user_id: &str) -> Result<String> {
    let raw_token = generate_token()?;
    let token_hash = sha256_hex(&raw_token);
    let now = now_epoch_secs();
    let expires_at = now + SESSION_TTL_SECONDS;
    let created_at = now_iso();

    db.prepare(
        "INSERT INTO sessions (token_hash, user_id, expires_at, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&[
        token_hash.into(),
        user_id.into(),
        js_i64(expires_at),
        created_at.into(),
    ])?
    .run()
    .await?;

    let secure = cookie_secure_attr(req);
    Ok(format!(
        "{SESSION_COOKIE_NAME}={raw_token}; Path=/; HttpOnly{secure}; SameSite=Lax; Max-Age={SESSION_TTL_SECONDS}"
    ))
}

/// Delete the current session row from D1 if present.
pub async fn delete_session(req: &Request, db: &D1Database) -> Result<()> {
    if let Some(raw_token) = get_cookie(req, SESSION_COOKIE_NAME) {
        let token_hash = sha256_hex(&raw_token);
        db.prepare("DELETE FROM sessions WHERE token_hash = ?")
            .bind(&[token_hash.into()])?
            .run()
            .await?;
    }
    Ok(())
}

/// Return a `Set-Cookie` header that clears the session cookie.
pub fn clear_session_cookie(req: &Request) -> String {
    let secure = cookie_secure_attr(req);
    format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly{secure}; SameSite=Lax; Max-Age=0")
}

/// Return the primary workspace tenant ID, creating a default workspace if none exists yet.
pub async fn ensure_default_tenant(db: &D1Database, name_hint: &str) -> Result<String> {
    if let Some(row) = db
        .prepare("SELECT id FROM tenants ORDER BY created_at ASC LIMIT 1")
        .first::<serde_json::Value>(None)
        .await?
    {
        let tid = row_str(&row, "id");
        if !tid.is_empty() {
            return Ok(tid);
        }
    }
    let id = generate_id();
    let name = if name_hint.trim().is_empty() {
        "Default Workspace"
    } else {
        name_hint.trim()
    };
    let short = &id[..8.min(id.len())];
    let slug = format!("{}-{short}", slugify(name));
    let now = now_iso();
    db.prepare(
        "INSERT INTO tenants (id, name, slug, plan, credits, created_at, updated_at)
         VALUES (?, ?, ?, 'free', 0, ?, ?)",
    )
    .bind(&[
        id.as_str().into(),
        name.into(),
        slug.as_str().into(),
        now.as_str().into(),
        now.as_str().into(),
    ])?
    .run()
    .await?;
    Ok(id)
}

/// Load a user's explicit input/output grants within their workspace from D1.
pub async fn load_user_permissions(
    db: &D1Database,
    tenant_id: &str,
    user_id: &str,
) -> Result<UserPermissions> {
    let input_rows = db
        .prepare(
            "SELECT p.input_id FROM input_permissions p
             JOIN inputs i ON i.id = p.input_id
             WHERE p.user_id = ? AND i.tenant_id = ? AND p.can_read = 1",
        )
        .bind(&[user_id.into(), tenant_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let input_read_ids = input_rows
        .iter()
        .map(|r| row_str(r, "input_id"))
        .filter(|s| !s.is_empty())
        .collect();

    let output_rows = db
        .prepare(
            "SELECT p.output_id, p.can_draft, p.can_publish, p.can_manage_subscribers
             FROM output_permissions p
             JOIN outputs o ON o.id = p.output_id
             WHERE p.user_id = ? AND o.tenant_id = ?",
        )
        .bind(&[user_id.into(), tenant_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let mut output_draft_ids = Vec::new();
    let mut output_publish_ids = Vec::new();
    let mut subscriber_manage_ids = Vec::new();
    for row in &output_rows {
        let oid = row_str(row, "output_id");
        if oid.is_empty() {
            continue;
        }
        if row_bool(row, "can_draft") {
            output_draft_ids.push(oid.clone());
        }
        if row_bool(row, "can_manage_subscribers") {
            subscriber_manage_ids.push(oid.clone());
        }
        if row_bool(row, "can_publish") {
            output_publish_ids.push(oid);
        }
    }

    Ok(UserPermissions {
        input_read_ids,
        output_draft_ids,
        output_publish_ids,
        subscriber_manage_ids,
    })
}

/// Resolve the authenticated principal from the session cookie.
pub async fn resolve_principal(req: &Request, db: &D1Database) -> Option<Principal> {
    let raw_token = get_cookie(req, SESSION_COOKIE_NAME)?;
    let token_hash = sha256_hex(&raw_token);
    let now = now_epoch_secs();

    let row = db
        .prepare(
            "SELECT s.expires_at,
                    u.id, u.tenant_id, u.oidc_sub, u.email, u.name, u.role, u.created_at, u.updated_at
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ?",
        )
        .bind(&[token_hash.clone().into()])
        .ok()?
        .first::<serde_json::Value>(None)
        .await
        .ok()??;

    if row_i64(&row, "expires_at") <= now {
        let _ = db
            .prepare("DELETE FROM sessions WHERE token_hash = ?")
            .bind(&[token_hash.into()])
            .ok()?
            .run()
            .await;
        return None;
    }

    let tenant_id = row_str(&row, "tenant_id");
    let user = User {
        id: row_str(&row, "id"),
        tenant_id: tenant_id.clone(),
        oidc_sub: row_opt_str(&row, "oidc_sub"),
        email: row_str(&row, "email"),
        name: row_opt_str(&row, "name"),
        role: UserRole::from_db(&row_str(&row, "role")),
        created_at: row_str(&row, "created_at"),
        updated_at: row_str(&row, "updated_at"),
    };

    let permissions = load_user_permissions(db, &tenant_id, &user.id).await.ok()?;
    Some(Principal {
        user,
        tenant_id,
        permissions,
    })
}

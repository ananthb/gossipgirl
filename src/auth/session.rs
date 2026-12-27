//! D1-backed hashed sessions, global principal resolution, and CSRF guard.

use worker::*;

use crate::auth::rbac::Principal;
use crate::db::{js_i64, row_bool, row_i64, row_opt_str, row_str};
use crate::helpers::{
    generate_id, generate_token, json_error, now_epoch_secs, now_iso, sha256_hex, slugify,
};
use crate::types::{Org, User, UserPermissions};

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

/// Ensure at least one org exists (used when bootstrapping an empty deployment).
pub async fn ensure_default_org(db: &D1Database, name_hint: &str) -> Result<String> {
    if let Some(row) = db
        .prepare("SELECT id FROM orgs ORDER BY created_at ASC LIMIT 1")
        .first::<serde_json::Value>(None)
        .await?
    {
        let id = row_str(&row, "id");
        if !id.is_empty() {
            return Ok(id);
        }
    }
    let id = generate_id();
    let name = if name_hint.trim().is_empty() {
        "Default Org"
    } else {
        name_hint.trim()
    };
    let short = &id[..8.min(id.len())];
    let slug = format!("{}-{short}", slugify(name));
    let now = now_iso();
    db.prepare(
        "INSERT INTO orgs (id, name, slug, currency, credits_balance, billing_exempt, created_at, updated_at)
         VALUES (?, ?, ?, 'USD', 0, 0, ?, ?)",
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

/// Load a user's unified grants across orgs, inputs, and outputs.
pub async fn load_user_permissions(db: &D1Database, user_id: &str) -> Result<UserPermissions> {
    let org_rows = db
        .prepare("SELECT org_id, can_admin, can_billing FROM org_permissions WHERE user_id = ?")
        .bind(&[user_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let mut org_admin_ids = Vec::new();
    let mut org_billing_ids = Vec::new();
    for row in &org_rows {
        let oid = row_str(row, "org_id");
        if oid.is_empty() {
            continue;
        }
        if row_bool(row, "can_admin") {
            org_admin_ids.push(oid.clone());
        }
        if row_bool(row, "can_billing") {
            org_billing_ids.push(oid);
        }
    }

    let input_rows = db
        .prepare("SELECT input_id FROM input_permissions WHERE user_id = ? AND can_read = 1")
        .bind(&[user_id.into()])?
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
            "SELECT output_id, can_draft, can_publish, can_manage_subscribers
             FROM output_permissions WHERE user_id = ?",
        )
        .bind(&[user_id.into()])?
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
        org_admin_ids,
        org_billing_ids,
        input_read_ids,
        output_draft_ids,
        output_publish_ids,
        subscriber_manage_ids,
    })
}

/// Load every org a user has any access to (via org grants, input grants, or output grants).
pub async fn load_user_orgs(db: &D1Database, user_id: &str) -> Result<Vec<Org>> {
    let rows = db
        .prepare(
            "SELECT o.id, o.name, o.slug, o.currency, o.credits_balance, o.billing_exempt,
                    COALESCE(op.can_admin, 0) AS can_admin,
                    COALESCE(op.can_billing, 0) AS can_billing
             FROM orgs o
             LEFT JOIN org_permissions op ON op.org_id = o.id AND op.user_id = ?1
             WHERE op.user_id IS NOT NULL
                OR EXISTS (
                    SELECT 1 FROM input_permissions ip
                    JOIN inputs i ON i.id = ip.input_id
                    WHERE ip.user_id = ?1 AND ip.can_read = 1 AND i.org_id = o.id
                )
                OR EXISTS (
                    SELECT 1 FROM output_permissions outp
                    JOIN outputs out ON out.id = outp.output_id
                    WHERE outp.user_id = ?1
                      AND (outp.can_draft = 1 OR outp.can_publish = 1 OR outp.can_manage_subscribers = 1)
                      AND out.org_id = o.id
                )
             ORDER BY o.name ASC",
        )
        .bind(&[user_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    Ok(rows
        .iter()
        .map(|r| {
            let can_admin = row_bool(r, "can_admin");
            Org {
                id: row_str(r, "id"),
                name: row_str(r, "name"),
                slug: row_str(r, "slug"),
                currency: row_str(r, "currency"),
                credits_balance: row_i64(r, "credits_balance"),
                billing_exempt: row_bool(r, "billing_exempt"),
                can_admin,
                can_billing: can_admin || row_bool(r, "can_billing"),
            }
        })
        .collect())
}

/// Resolve the authenticated global principal from the session cookie.
pub async fn resolve_principal(req: &Request, db: &D1Database) -> Option<Principal> {
    let raw_token = get_cookie(req, SESSION_COOKIE_NAME)?;
    let token_hash = sha256_hex(&raw_token);
    let now = now_epoch_secs();

    let row = db
        .prepare(
            "SELECT s.expires_at,
                    u.id, u.oidc_sub, u.email, u.name, u.created_at, u.updated_at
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

    let user = User {
        id: row_str(&row, "id"),
        oidc_sub: row_opt_str(&row, "oidc_sub"),
        email: row_str(&row, "email"),
        name: row_opt_str(&row, "name"),
        created_at: row_str(&row, "created_at"),
        updated_at: row_str(&row, "updated_at"),
    };

    let permissions = load_user_permissions(db, &user.id).await.ok()?;
    let orgs = load_user_orgs(db, &user.id).await.ok()?;
    Some(Principal {
        user,
        orgs,
        permissions,
    })
}

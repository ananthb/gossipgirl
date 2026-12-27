//! D1-backed hashed sessions, tenant resolution, and CSRF request-header guard.

use worker::*;

use crate::auth::rbac::Principal;
use crate::db::{js_i64, row_bool, row_i64, row_opt_str, row_str};
use crate::helpers::{
    generate_id, generate_token, json_error, now_epoch_secs, now_iso, sha256_hex, slugify,
};
use crate::types::{Tenant, User, UserPermissions, UserRole};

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

    // Default active_tenant_id to the user's first tenant membership (if any).
    let first_tenant = db
        .prepare(
            "SELECT tenant_id FROM tenant_members WHERE user_id = ? ORDER BY created_at ASC LIMIT 1",
        )
        .bind(&[user_id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .and_then(|r| row_opt_str(&r, "tenant_id"));
    let active_js = match first_tenant {
        Some(tid) => tid.into(),
        None => wasm_bindgen::JsValue::NULL,
    };

    db.prepare(
        "INSERT INTO sessions (token_hash, user_id, active_tenant_id, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&[
        token_hash.into(),
        user_id.into(),
        active_js,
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

/// Update `sessions.active_tenant_id` for the current request's session.
pub async fn set_session_tenant(req: &Request, db: &D1Database, tenant_id: &str) -> Result<()> {
    if let Some(raw_token) = get_cookie(req, SESSION_COOKIE_NAME) {
        let token_hash = sha256_hex(&raw_token);
        db.prepare("UPDATE sessions SET active_tenant_id = ? WHERE token_hash = ?")
            .bind(&[tenant_id.into(), token_hash.into()])?
            .run()
            .await?;
    }
    Ok(())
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

/// Load a user's explicit input/output grants within a specific tenant from D1.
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

async fn load_user_tenants(
    db: &D1Database,
    user_id: &str,
    is_superadmin: bool,
) -> Result<Vec<Tenant>> {
    let rows = if is_superadmin {
        db.prepare(
            "SELECT t.id, t.name, t.slug, t.plan, t.credits,
                    COALESCE(tm.role, 'owner') AS role
             FROM tenants t
             LEFT JOIN tenant_members tm ON tm.tenant_id = t.id AND tm.user_id = ?
             ORDER BY t.name ASC",
        )
        .bind(&[user_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?
    } else {
        db.prepare(
            "SELECT t.id, t.name, t.slug, t.plan, t.credits, tm.role
             FROM tenant_members tm
             JOIN tenants t ON t.id = tm.tenant_id
             WHERE tm.user_id = ?
             ORDER BY t.name ASC",
        )
        .bind(&[user_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?
    };

    Ok(rows
        .iter()
        .map(|r| Tenant {
            id: row_str(r, "id"),
            name: row_str(r, "name"),
            slug: row_str(r, "slug"),
            plan: row_str(r, "plan"),
            credits: row_i64(r, "credits"),
            role: if is_superadmin {
                UserRole::Owner
            } else {
                UserRole::from_db(&row_str(r, "role"))
            },
        })
        .collect())
}

async fn ensure_personal_tenant(db: &D1Database, user: &User) -> Result<Tenant> {
    let id = generate_id();
    let label = user
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| user.email.split('@').next().unwrap_or("Workspace"));
    let name = format!("{label}'s Workspace");
    let short = &id[..8.min(id.len())];
    let slug = format!("{}-{short}", slugify(label));
    let now = now_iso();
    db.batch(vec![
        db.prepare(
            "INSERT INTO tenants (id, name, slug, plan, credits, created_at, updated_at)
             VALUES (?, ?, ?, 'free', 0, ?, ?)",
        )
        .bind(&[
            id.as_str().into(),
            name.as_str().into(),
            slug.as_str().into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?,
        db.prepare(
            "INSERT INTO tenant_members (tenant_id, user_id, role, created_at, updated_at)
             VALUES (?, ?, 'owner', ?, ?)",
        )
        .bind(&[
            id.as_str().into(),
            user.id.as_str().into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?,
    ])
    .await?;
    Ok(Tenant {
        id,
        name,
        slug,
        plan: "free".to_string(),
        credits: 0,
        role: UserRole::Owner,
    })
}

/// Resolve the authenticated principal and active tenant from the session cookie.
pub async fn resolve_principal(req: &Request, db: &D1Database) -> Option<Principal> {
    let raw_token = get_cookie(req, SESSION_COOKIE_NAME)?;
    let token_hash = sha256_hex(&raw_token);
    let now = now_epoch_secs();

    let row = db
        .prepare(
            "SELECT s.expires_at, s.active_tenant_id,
                    u.id, u.oidc_sub, u.email, u.name, u.is_superadmin, u.created_at, u.updated_at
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

    let is_superadmin = row_bool(&row, "is_superadmin");
    let mut user = User {
        id: row_str(&row, "id"),
        oidc_sub: row_opt_str(&row, "oidc_sub"),
        email: row_str(&row, "email"),
        name: row_opt_str(&row, "name"),
        is_superadmin,
        role: if is_superadmin {
            UserRole::Owner
        } else {
            UserRole::Editor
        },
        created_at: row_str(&row, "created_at"),
        updated_at: row_str(&row, "updated_at"),
    };

    let mut tenants = load_user_tenants(db, &user.id, is_superadmin).await.ok()?;
    if tenants.is_empty() {
        let personal = ensure_personal_tenant(db, &user).await.ok()?;
        tenants.push(personal);
    }

    let requested_tid = row_opt_str(&row, "active_tenant_id");
    let active = requested_tid
        .as_deref()
        .and_then(|tid| tenants.iter().find(|t| t.id == tid))
        .unwrap_or(&tenants[0]);
    let tenant_id = active.id.clone();
    let tenant_role = if is_superadmin {
        UserRole::Owner
    } else {
        active.role
    };
    user.role = tenant_role;

    if requested_tid.as_deref() != Some(tenant_id.as_str()) {
        let _ = db
            .prepare("UPDATE sessions SET active_tenant_id = ? WHERE token_hash = ?")
            .bind(&[tenant_id.as_str().into(), token_hash.into()])
            .ok()?
            .run()
            .await;
    }

    let permissions = load_user_permissions(db, &tenant_id, &user.id).await.ok()?;
    Some(Principal {
        user,
        tenant_id,
        tenant_role,
        tenants,
        permissions,
    })
}

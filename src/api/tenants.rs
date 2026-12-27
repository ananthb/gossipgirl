//! Tenant listing, creation, and active-workspace switching (`/api/tenants/*`).

use serde::Deserialize;
use worker::*;

use crate::auth::session::set_session_tenant;
use crate::auth::Principal;
use crate::helpers::{generate_id, json_error, json_response, now_iso, slugify};
use crate::types::{Tenant, UserRole};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateTenantBody {
    name: String,
    #[serde(default)]
    slug: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchTenantBody {
    tenant_id: String,
}

/// `GET /api/tenants`: list workspaces the authenticated user can access.
pub async fn list(principal: &Principal) -> Result<Response> {
    json_response(
        &serde_json::json!({
            "activeTenantId": principal.tenant_id,
            "tenants": principal.tenants,
        }),
        200,
    )
}

/// `POST /api/tenants`: create a new workspace with the caller as owner and switch to it.
pub async fn create(mut req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let body: CreateTenantBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid workspace: {e}"), 400),
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Workspace name is required.", 400);
    }
    let id = generate_id();
    let short = &id[..8.min(id.len())];
    let slug = body
        .slug
        .as_deref()
        .map(slugify)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let base = slugify(name);
            if base.is_empty() {
                format!("ws-{short}")
            } else {
                format!("{base}-{short}")
            }
        });
    let now = now_iso();

    db.batch(vec![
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
        ])?,
        db.prepare(
            "INSERT INTO tenant_members (tenant_id, user_id, role, created_at, updated_at)
             VALUES (?, ?, 'owner', ?, ?)",
        )
        .bind(&[
            id.as_str().into(),
            principal.user.id.as_str().into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?,
    ])
    .await?;

    set_session_tenant(&req, db, &id).await?;
    let tenant = Tenant {
        id,
        name: name.to_string(),
        slug,
        plan: "free".to_string(),
        credits: 0,
        role: UserRole::Owner,
    };
    json_response(&serde_json::json!({ "tenant": tenant }), 201)
}

/// `POST /api/tenants/switch`: switch the active workspace for the current session.
pub async fn switch(mut req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let body: SwitchTenantBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid tenant switch: {e}"), 400),
    };
    let target = body.tenant_id.trim();
    if target.is_empty() || !principal.tenants.iter().any(|t| t.id == target) {
        return json_error(
            "forbidden",
            "You do not have access to that workspace.",
            403,
        );
    }
    set_session_tenant(&req, db, target).await?;
    json_response(&serde_json::json!({ "ok": true, "tenantId": target }), 200)
}

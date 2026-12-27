//! Org listing, creation, and settings (`/api/orgs/*`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::helpers::{generate_id, json_error, json_response, now_iso, slugify};
use crate::types::Org;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrgWriteBody {
    name: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    currency: Option<String>,
}

/// `GET /api/orgs`: list orgs the user has any grant on.
pub async fn list(principal: &Principal) -> Result<Response> {
    json_response(&serde_json::json!({ "orgs": principal.orgs }), 200)
}

/// `POST /api/orgs`: create a new org and grant the creator `can_admin` + `can_billing`.
pub async fn create(mut req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let body: OrgWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid org payload: {e}"), 400),
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Org name is required.", 400);
    }
    let currency = match body
        .currency
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .as_deref()
    {
        Some("INR") => "INR",
        _ => "USD",
    };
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
                format!("org-{short}")
            } else {
                format!("{base}-{short}")
            }
        });
    let now = now_iso();

    db.batch(vec![
        db.prepare(
            "INSERT INTO orgs (id, name, slug, currency, credits_balance, billing_exempt, created_at, updated_at)
             VALUES (?, ?, ?, ?, 0, 0, ?, ?)",
        )
        .bind(&[
            id.as_str().into(),
            name.into(),
            slug.as_str().into(),
            currency.into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?,
        db.prepare(
            "INSERT INTO org_permissions (user_id, org_id, can_admin, can_billing, created_at, updated_at)
             VALUES (?, ?, 1, 1, ?, ?)",
        )
        .bind(&[
            principal.user.id.as_str().into(),
            id.as_str().into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?,
    ])
    .await?;

    let org = Org {
        id,
        name: name.to_string(),
        slug,
        currency: currency.to_string(),
        credits_balance: 0,
        billing_exempt: false,
        can_admin: true,
        can_billing: true,
    };
    json_response(&serde_json::json!({ "org": org }), 201)
}

/// `PUT /api/orgs/:id`: update org name or currency (requires `can_admin` on `:id`).
pub async fn update(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    org_id: &str,
) -> Result<Response> {
    if let Err(e) = principal.require_org_admin(org_id) {
        return e.into_response();
    }
    let body: OrgWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid org payload: {e}"), 400),
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Org name is required.", 400);
    }
    let currency = match body
        .currency
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .as_deref()
    {
        Some("INR") => Some("INR"),
        Some("USD") => Some("USD"),
        _ => None,
    };
    let now = now_iso();
    if let Some(curr) = currency {
        db.prepare("UPDATE orgs SET name = ?, currency = ?, updated_at = ? WHERE id = ?")
            .bind(&[name.into(), curr.into(), now.into(), org_id.into()])?
            .run()
            .await?;
    } else {
        db.prepare("UPDATE orgs SET name = ?, updated_at = ? WHERE id = ?")
            .bind(&[name.into(), now.into(), org_id.into()])?
            .run()
            .await?;
    }
    json_response(&serde_json::json!({ "ok": true }), 200)
}

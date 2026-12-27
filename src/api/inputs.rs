//! CRUD and live connection testing for read-only content inputs (`/api/inputs`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::crypto::{decrypt_secret, encrypt_secret};
use crate::db::{
    js_bool, js_opt_str, query_param, resolve_admin_org_id, row_bool, row_opt_str, row_str,
};
use crate::helpers::{generate_id, json_error, json_response, now_iso};
use crate::inputs::fetch_input_items;
use crate::types::HugoGitConfig;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InputWriteBody {
    #[serde(default)]
    org_id: Option<String>,
    name: String,
    #[serde(default = "default_kind")]
    kind: String,
    config: HugoGitConfig,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_kind() -> String {
    "hugo_git".to_string()
}

fn default_true() -> bool {
    true
}

fn row_to_json(row: &serde_json::Value) -> serde_json::Value {
    let config: serde_json::Value = serde_json::from_str(&row_str(row, "config_json"))
        .unwrap_or_else(|_| serde_json::json!({}));
    let has_secret = row_opt_str(row, "secret_encrypted").is_some_and(|s| !s.is_empty());
    serde_json::json!({
        "id": row_str(row, "id"),
        "orgId": row_str(row, "org_id"),
        "name": row_str(row, "name"),
        "kind": row_str(row, "kind"),
        "config": config,
        "hasSecret": has_secret,
        "enabled": row_bool(row, "enabled"),
        "lastCheckedAt": row_opt_str(row, "last_checked_at"),
        "lastStatus": row_opt_str(row, "last_status"),
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    })
}

pub async fn list(req: &Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let org_filter = query_param(req, "orgId");
    let rows = db
        .prepare("SELECT * FROM inputs ORDER BY name ASC")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .filter(|r| {
            let oid = row_str(r, "org_id");
            org_filter.as_deref().is_none_or(|f| f == oid)
                && principal.can_read_input(&row_str(r, "id"), &oid)
        })
        .map(row_to_json)
        .collect();
    json_response(&serde_json::json!({ "inputs": items }), 200)
}

pub async fn create(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let body: InputWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid feed: {e}"), 400),
    };
    let org_id = match resolve_admin_org_id(principal, body.org_id.as_deref()) {
        Ok(id) => id,
        Err(msg) => return json_error("invalid_org", msg, 400),
    };
    if let Err(e) = principal.require_org_admin(&org_id) {
        return e.into_response();
    }
    if body.name.trim().is_empty() {
        return json_error("invalid_body", "Feed name is required.", 400);
    }
    if body.kind != "hugo_git" {
        return json_error("invalid_kind", "Only Hugo feeds are supported.", 400);
    }

    let id = generate_id();
    let now = now_iso();
    let config_json = serde_json::to_string(&body.config)
        .map_err(|e| Error::from(format!("serialize config: {e}")))?;
    let secret_encrypted = match body
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(encrypt_secret(env, raw).await?),
        None => None,
    };

    db.prepare(
        "INSERT INTO inputs (id, org_id, name, kind, config_json, secret_encrypted, enabled, last_checked_at, last_status, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        org_id.as_str().into(),
        body.name.trim().into(),
        body.kind.into(),
        config_json.into(),
        js_opt_str(secret_encrypted.as_deref()),
        js_bool(body.enabled),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM inputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Created input not found"))?;
    json_response(&row_to_json(&row), 201)
}

pub async fn update(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let existing = db
        .prepare("SELECT org_id, secret_encrypted FROM inputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Feed not found.", 404);
    };
    let org_id = row_str(&existing, "org_id");
    if let Err(e) = principal.require_org_admin(&org_id) {
        return e.into_response();
    }

    let body: InputWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid feed: {e}"), 400),
    };
    if body.name.trim().is_empty() {
        return json_error("invalid_body", "Feed name is required.", 400);
    }

    let secret_encrypted = match body.secret.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(encrypt_secret(env, raw).await?),
        Some(_) => None,
        None => row_opt_str(&existing, "secret_encrypted"),
    };
    let config_json = serde_json::to_string(&body.config)
        .map_err(|e| Error::from(format!("serialize config: {e}")))?;
    let now = now_iso();

    db.prepare(
        "UPDATE inputs SET name = ?, kind = ?, config_json = ?, secret_encrypted = ?, enabled = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&[
        body.name.trim().into(),
        body.kind.into(),
        config_json.into(),
        js_opt_str(secret_encrypted.as_deref()),
        js_bool(body.enabled),
        now.into(),
        id.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM inputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Updated input not found"))?;
    json_response(&row_to_json(&row), 200)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let existing = db
        .prepare("SELECT org_id FROM inputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Feed not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }
    db.prepare("DELETE FROM inputs WHERE id = ?")
        .bind(&[id.into()])?
        .run()
        .await?;
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn test_input(
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let row = db
        .prepare("SELECT * FROM inputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(row) = row else {
        return json_error("not_found", "Feed not found.", 404);
    };
    if let Err(e) = principal.require_input_read(id, &row_str(&row, "org_id")) {
        return e.into_response();
    }

    let kind = row_str(&row, "kind");
    let config_json = row_str(&row, "config_json");
    let secret = match row_opt_str(&row, "secret_encrypted") {
        Some(enc) => Some(decrypt_secret(env, &enc).await?),
        None => None,
    };

    let now = now_iso();
    match fetch_input_items(&kind, &config_json, secret.as_deref()).await {
        Ok(items) => {
            let status_msg = format!("ok: {} items", items.len());
            db.prepare("UPDATE inputs SET last_checked_at = ?, last_status = ?, updated_at = ? WHERE id = ?")
                .bind(&[now.clone().into(), status_msg.clone().into(), now.into(), id.into()])?
                .run()
                .await?;
            json_response(
                &serde_json::json!({
                    "ok": true,
                    "itemCount": items.len(),
                    "items": items.into_iter().take(20).collect::<Vec<_>>(),
                    "message": status_msg,
                }),
                200,
            )
        }
        Err(e) => {
            let msg = e.to_string();
            db.prepare("UPDATE inputs SET last_checked_at = ?, last_status = ?, updated_at = ? WHERE id = ?")
                .bind(&[now.clone().into(), msg.clone().into(), now.into(), id.into()])?
                .run()
                .await?;
            json_response(
                &serde_json::json!({
                    "ok": false,
                    "itemCount": 0,
                    "items": [],
                    "message": msg,
                }),
                200,
            )
        }
    }
}

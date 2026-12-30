//! Sender Accounts CRUD (`/api/accounts`) and list-account attachment (`/api/outputs/:id/accounts`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::crypto::encrypt_secret;
use crate::db::{js_bool, query_param, resolve_admin_org_id, row_bool, row_opt_str, row_str};
use crate::helpers::{generate_id, json_error, json_response, normalize_email, now_iso};
use crate::types::Channel;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountWriteBody {
    #[serde(default)]
    org_id: Option<String>,
    name: String,
    channel: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default)]
    display_address: Option<String>,
    #[serde(default)]
    config: Option<serde_json::Value>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputAccountsBody {
    account_ids: Vec<String>,
}

fn row_to_json(row: &serde_json::Value) -> serde_json::Value {
    let config: serde_json::Value = serde_json::from_str(&row_str(row, "config_json"))
        .unwrap_or_else(|_| serde_json::json!({}));
    let has_secret = row_opt_str(row, "secret_encrypted").is_some_and(|s| !s.is_empty());
    serde_json::json!({
        "id": row_str(row, "id"),
        "orgId": row_str(row, "org_id"),
        "name": row_str(row, "name"),
        "channel": row_str(row, "channel"),
        "provider": row_str(row, "provider"),
        "deliveryMode": row_str(row, "delivery_mode"),
        "externalId": row_opt_str(row, "external_id").unwrap_or_default(),
        "displayAddress": row_str(row, "display_address"),
        "config": config,
        "hasSecret": has_secret,
        "tokenExpiresAt": row_opt_str(row, "token_expires_at"),
        "enabled": row_bool(row, "enabled"),
        "status": row_str(row, "status"),
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    })
}

fn default_provider_for(channel: Channel) -> &'static str {
    match channel {
        Channel::Email => "cloudflare_email",
        Channel::WhatsApp => "whatsapp_cloud",
        Channel::WhatsAppChannel => "whatsapp_channel",
        Channel::Instagram => "instagram_graph",
    }
}

pub async fn list(req: &Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let org_filter = query_param(req, "orgId");
    let rows = db
        .prepare("SELECT * FROM accounts ORDER BY created_at DESC")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let accounts: Vec<_> = rows
        .iter()
        .filter(|r| {
            let oid = row_str(r, "org_id");
            org_filter.as_deref().is_none_or(|f| f == oid) && principal.can_admin_org(&oid)
        })
        .map(row_to_json)
        .collect();
    json_response(&serde_json::json!({ "accounts": accounts }), 200)
}

pub async fn create(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let body: AccountWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => {
            return json_error(
                "invalid_body",
                &format!("Invalid account payload: {e}"),
                400,
            )
        }
    };
    let org_id = match resolve_admin_org_id(principal, body.org_id.as_deref()) {
        Ok(id) => id,
        Err(msg) => return json_error("invalid_org", msg, 400),
    };
    if let Err(e) = principal.require_org_admin(&org_id) {
        return e.into_response();
    }
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Account name is required.", 400);
    }
    let Some(channel) = Channel::from_db(body.channel.trim()) else {
        return json_error(
            "invalid_channel",
            "Channel must be 'email', 'whatsapp', 'whatsapp_channel', or 'instagram'.",
            400,
        );
    };
    if !cfg!(feature = "whatsapp")
        && matches!(channel, Channel::WhatsApp | Channel::WhatsAppChannel)
    {
        return json_error(
            "feature_disabled",
            "WhatsApp accounts are disabled in this build.",
            400,
        );
    }
    let provider = body
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_provider_for(channel));
    if !matches!(
        provider,
        "cloudflare_email"
            | "cloudflare_api"
            | "whatsapp_cloud"
            | "whatsapp_channel"
            | "instagram_graph"
    ) {
        return json_error("invalid_provider", "Unsupported account provider.", 400);
    }
    if provider == "cloudflare_api" && channel != Channel::Email {
        return json_error(
            "invalid_provider",
            "cloudflare_api is only valid for email accounts.",
            400,
        );
    }
    let delivery_mode = if channel.is_broadcast() {
        "broadcast"
    } else {
        "direct"
    };

    let mut config = body.config.unwrap_or_else(|| serde_json::json!({}));
    let display_address = match channel {
        Channel::Email => {
            let raw = body
                .display_address
                .as_deref()
                .or_else(|| config.get("fromEmail").and_then(|v| v.as_str()))
                .unwrap_or("");
            let Some(email) = normalize_email(raw) else {
                return json_error(
                    "invalid_email",
                    "Valid sender email address is required.",
                    400,
                );
            };
            if let Some(obj) = config.as_object_mut() {
                obj.insert(
                    "fromEmail".to_string(),
                    serde_json::Value::String(email.clone()),
                );
                obj.entry("fromName".to_string())
                    .or_insert_with(|| serde_json::Value::String(name.to_string()));
            }
            email
        }
        Channel::WhatsApp | Channel::WhatsAppChannel | Channel::Instagram => body
            .display_address
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string(),
    };

    let external_id = body
        .external_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            config
                .get("phoneNumberId")
                .or_else(|| config.get("channelId"))
                .or_else(|| config.get("igUserId"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string);
    if matches!(
        channel,
        Channel::WhatsApp | Channel::WhatsAppChannel | Channel::Instagram
    ) && external_id.is_none()
    {
        return json_error(
            "invalid_body",
            match channel {
                Channel::WhatsApp => "WhatsApp phoneNumberId is required.",
                Channel::WhatsAppChannel => "WhatsApp Channel ID is required.",
                Channel::Instagram => "Instagram Business User ID (igUserId) is required.",
                Channel::Email => unreachable!(),
            },
            400,
        );
    }

    if provider == "cloudflare_api" {
        let cf_acct = config
            .get("accountId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let has_secret = body
            .secret
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        if cf_acct.is_none() || !has_secret {
            return json_error(
                "invalid_body",
                "Cloudflare Email API accounts require config.accountId and an Email Sending Write API token.",
                400,
            );
        }
    }

    let secret_encrypted = match body
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(secret) => Some(encrypt_secret(env, secret).await?),
        None => None,
    };

    let id = generate_id();
    let now = now_iso();
    let ext_js = match &external_id {
        Some(s) => s.as_str().into(),
        None => wasm_bindgen::JsValue::NULL,
    };
    let sec_js = match &secret_encrypted {
        Some(s) => s.as_str().into(),
        None => wasm_bindgen::JsValue::NULL,
    };
    db.prepare(
        "INSERT INTO accounts (
            id, org_id, name, channel, provider, delivery_mode, external_id, display_address,
            config_json, secret_encrypted, enabled, status, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'active', ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        org_id.as_str().into(),
        name.into(),
        channel.as_db().into(),
        provider.into(),
        delivery_mode.into(),
        ext_js,
        display_address.into(),
        config.to_string().into(),
        sec_js,
        js_bool(body.enabled),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM accounts WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Account disappeared"))?;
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
        .prepare("SELECT * FROM accounts WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Account not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }

    let body: AccountWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => {
            return json_error(
                "invalid_body",
                &format!("Invalid account payload: {e}"),
                400,
            )
        }
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Account name is required.", 400);
    }

    let channel_str = row_str(&existing, "channel");
    let display_address = body
        .display_address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| row_str(&existing, "display_address"));
    let external_id = body
        .external_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| row_opt_str(&existing, "external_id"));
    let mut config: serde_json::Value = match body.config {
        Some(v) => v,
        None => serde_json::from_str(&row_str(&existing, "config_json"))
            .unwrap_or_else(|_| serde_json::json!({})),
    };
    if channel_str == "email" {
        if let Some(obj) = config.as_object_mut() {
            obj.insert(
                "fromName".to_string(),
                serde_json::Value::String(name.to_string()),
            );
            if !display_address.is_empty() {
                obj.insert(
                    "fromEmail".to_string(),
                    serde_json::Value::String(display_address.clone()),
                );
            }
        }
    }
    let config_json = config.to_string();
    let secret_encrypted = match body
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(secret) => Some(encrypt_secret(env, secret).await?),
        None => row_opt_str(&existing, "secret_encrypted"),
    };

    let ext_js = match &external_id {
        Some(s) => s.as_str().into(),
        None => wasm_bindgen::JsValue::NULL,
    };
    let sec_js = match &secret_encrypted {
        Some(s) => s.as_str().into(),
        None => wasm_bindgen::JsValue::NULL,
    };
    let now = now_iso();
    db.prepare(
        "UPDATE accounts
         SET name = ?, external_id = ?, display_address = ?, config_json = ?,
             secret_encrypted = ?, enabled = ?, updated_at = ?
         WHERE id = ? AND channel = ?",
    )
    .bind(&[
        name.into(),
        ext_js,
        display_address.into(),
        config_json.clone().into(),
        sec_js,
        js_bool(body.enabled),
        now.into(),
        id.into(),
        channel_str.into(),
    ])?
    .run()
    .await?;

    db.prepare("UPDATE output_accounts SET config_json = ? WHERE account_id = ?")
        .bind(&[config_json.into(), id.into()])?
        .run()
        .await?;

    let row = db
        .prepare("SELECT * FROM accounts WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Account disappeared"))?;
    json_response(&row_to_json(&row), 200)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let existing = db
        .prepare("SELECT org_id FROM accounts WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Account not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }
    let result = db
        .prepare(
            "DELETE FROM accounts WHERE id = ?1
             AND NOT EXISTS (
                 SELECT 1 FROM deliveries d JOIN issues i ON i.id = d.issue_id
                 WHERE d.account_id = ?1 AND i.status = 'sending'
             )",
        )
        .bind(&[id.into()])?
        .run()
        .await?;
    if result.meta()?.and_then(|m| m.changes) != Some(1) {
        return json_error(
            "account_in_use",
            "Account not found or currently sending a campaign.",
            409,
        );
    }
    json_response(&serde_json::json!({ "ok": true }), 200)
}

/// `PUT /api/outputs/:id/accounts`: replace the Sender Accounts attached to a Subscriber List.
pub async fn set_output_accounts(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    output_id: &str,
) -> Result<Response> {
    let exists = db
        .prepare("SELECT id, org_id FROM outputs WHERE id = ?")
        .bind(&[output_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(exists) = exists else {
        return json_error("not_found", "Subscriber list not found.", 404);
    };
    let org_id = row_str(&exists, "org_id");
    if let Err(e) = principal.require_org_admin(&org_id) {
        return e.into_response();
    }
    let body: OutputAccountsBody = match req.json().await {
        Ok(b) => b,
        Err(e) => {
            return json_error(
                "invalid_body",
                &format!("Invalid accountIds payload: {e}"),
                400,
            )
        }
    };
    let mut ids = Vec::new();
    for raw in body.account_ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !ids.iter().any(|x| x == trimmed) {
            ids.push(trimmed.to_string());
        }
    }

    let now = now_iso();
    let mut stmts = vec![db
        .prepare("DELETE FROM output_accounts WHERE output_id = ?")
        .bind(&[output_id.into()])?];
    for acct_id in &ids {
        stmts.push(
            db.prepare(
                "INSERT INTO output_accounts (output_id, account_id, channel, config_json, created_at)
                 SELECT ?1, id, channel, config_json, ?2 FROM accounts WHERE id = ?3 AND org_id = ?4",
            )
            .bind(&[
                output_id.into(),
                now.clone().into(),
                acct_id.as_str().into(),
                org_id.as_str().into(),
            ])?,
        );
    }
    db.batch(stmts).await?;

    let attached = db
        .prepare(
            "SELECT a.* FROM output_accounts oa
             JOIN accounts a ON a.id = oa.account_id
             WHERE oa.output_id = ?
             ORDER BY a.channel, a.name",
        )
        .bind(&[output_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let accounts: Vec<_> = attached.iter().map(row_to_json).collect();
    json_response(
        &serde_json::json!({ "outputId": output_id, "accounts": accounts }),
        200,
    )
}

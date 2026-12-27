//! CRUD for write-only newsletter outputs (`/api/outputs`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{
    count_query, js_bool, js_opt_str, query_param, resolve_admin_org_id, row_bool, row_opt_str,
    row_str,
};
use crate::helpers::{
    env_opt, generate_id, json_error, json_response, normalize_email, now_iso, slugify,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputWriteBody {
    #[serde(default)]
    org_id: Option<String>,
    name: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    from_name: Option<String>,
    #[serde(default)]
    from_email: Option<String>,
    #[serde(default)]
    reply_to: Option<String>,
    #[serde(default = "default_true")]
    double_optin: bool,
    #[serde(default = "default_true")]
    public_signup: bool,
    #[serde(default)]
    account_ids: Vec<String>,
}

fn default_true() -> bool {
    true
}

async fn row_to_json(db: &D1Database, row: &serde_json::Value) -> Result<serde_json::Value> {
    let id = row_str(row, "id");
    let subscriber_count = count_query(
        db,
        "SELECT COUNT(DISTINCT subscriber_id) AS cnt FROM endpoint_subscriptions WHERE output_id = ? AND status = 'confirmed'",
        &[id.clone().into()],
    )
    .await?;
    let acct_rows = db
        .prepare(
            "SELECT a.id, a.name, a.channel, a.provider, a.delivery_mode, a.display_address, a.enabled
             FROM output_accounts oa
             JOIN accounts a ON a.id = oa.account_id
             WHERE oa.output_id = ?
             ORDER BY a.channel, a.name",
        )
        .bind(&[id.clone().into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let accounts: Vec<_> = acct_rows
        .iter()
        .map(|a| {
            serde_json::json!({
                "id": row_str(a, "id"),
                "name": row_str(a, "name"),
                "channel": row_str(a, "channel"),
                "provider": row_str(a, "provider"),
                "deliveryMode": row_str(a, "delivery_mode"),
                "displayAddress": row_str(a, "display_address"),
                "enabled": row_bool(a, "enabled"),
            })
        })
        .collect();
    let account_ids: Vec<String> = acct_rows.iter().map(|a| row_str(a, "id")).collect();

    let from_name = row_str(row, "from_name");
    let branding = crate::email::render::EmailBranding::from_json(
        row_opt_str(row, "branding_json").as_deref(),
        &from_name,
        None,
    );

    Ok(serde_json::json!({
        "id": id,
        "orgId": row_str(row, "org_id"),
        "name": row_str(row, "name"),
        "slug": row_str(row, "slug"),
        "description": row_str(row, "description"),
        "fromName": from_name,
        "fromEmail": row_str(row, "from_email"),
        "replyTo": row_opt_str(row, "reply_to"),
        "doubleOptin": row_bool(row, "double_optin"),
        "publicSignup": row_bool(row, "public_signup"),
        "branding": branding,
        "subscriberCount": subscriber_count,
        "accountIds": account_ids,
        "accounts": accounts,
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    }))
}

pub async fn list(req: &Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let org_filter = query_param(req, "orgId");
    let rows = db
        .prepare("SELECT * FROM outputs ORDER BY name ASC")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let mut outputs = Vec::new();
    for row in &rows {
        let id = row_str(row, "id");
        let oid = row_str(row, "org_id");
        if org_filter.as_deref().is_some_and(|f| f != oid) {
            continue;
        }
        if principal.can_draft_output(&id, &oid) || principal.can_manage_subscribers(&id, &oid) {
            let mut output = row_to_json(db, row).await?;
            if !principal.can_manage_subscribers(&id, &oid) {
                output["subscriberCount"] = serde_json::Value::Null;
            }
            outputs.push(output);
        }
    }
    json_response(&serde_json::json!({ "outputs": outputs }), 200)
}

pub async fn create(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let body: OutputWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid mailing list: {e}"), 400),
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
        return json_error("invalid_body", "Mailing list name is required.", 400);
    }
    let slug = body
        .slug
        .as_deref()
        .map(slugify)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| slugify(name));
    let from_name = body
        .from_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| env_opt(env, "DEFAULT_FROM_NAME"))
        .unwrap_or_else(|| name.to_string());
    let from_email_raw = body
        .from_email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| env_opt(env, "DEFAULT_FROM_EMAIL"))
        .unwrap_or_else(|| "hello@example.com".to_string());
    let Some(from_email) = normalize_email(&from_email_raw) else {
        return json_error("invalid_email", "Invalid fromEmail address.", 400);
    };
    let reply_to = match body
        .reply_to
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match normalize_email(raw) {
            Some(v) => Some(v),
            None => return json_error("invalid_email", "Invalid replyTo address.", 400),
        },
        None => None,
    };

    let id = generate_id();
    let now = now_iso();
    let mut stmts = vec![db
        .prepare(
            "INSERT INTO outputs (id, org_id, name, slug, description, from_name, from_email, reply_to, double_optin, public_signup, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&[
            id.clone().into(),
            org_id.as_str().into(),
            name.into(),
            slug.into(),
            body.description.trim().into(),
            from_name.clone().into(),
            from_email.clone().into(),
            js_opt_str(reply_to.as_deref()),
            js_bool(body.double_optin),
            js_bool(body.public_signup),
            now.clone().into(),
            now.clone().into(),
        ])?];
    if body.account_ids.is_empty() {
        let acct_id = format!("acct:email:{id}");
        let cfg = serde_json::json!({
            "fromName": from_name,
            "fromEmail": from_email,
            "replyTo": reply_to.clone().unwrap_or_default(),
        })
        .to_string();
        stmts.push(
            db.prepare(
                "INSERT INTO accounts (id, org_id, name, channel, provider, delivery_mode, external_id, display_address, config_json, secret_encrypted, enabled, status, created_at, updated_at)
                 VALUES (?, ?, ?, 'email', 'cloudflare_email', 'direct', NULL, ?, ?, NULL, 1, 'active', ?, ?)",
            )
            .bind(&[
                acct_id.clone().into(),
                org_id.as_str().into(),
                format!("{name} (Email)").into(),
                from_email.into(),
                cfg.clone().into(),
                now.clone().into(),
                now.clone().into(),
            ])?,
        );
        stmts.push(
            db.prepare(
                "INSERT INTO output_accounts (output_id, account_id, channel, config_json, created_at)
                 VALUES (?, ?, 'email', ?, ?)",
            )
            .bind(&[id.clone().into(), acct_id.into(), cfg.into(), now.into()])?,
        );
    } else {
        for acct_id in &body.account_ids {
            let trimmed = acct_id.trim();
            if !trimmed.is_empty() {
                stmts.push(
                    db.prepare(
                        "INSERT OR IGNORE INTO output_accounts (output_id, account_id, channel, config_json, created_at)
                         SELECT ?1, id, channel, config_json, ?2 FROM accounts WHERE id = ?3 AND org_id = ?4",
                    )
                    .bind(&[
                        id.clone().into(),
                        now.clone().into(),
                        trimmed.into(),
                        org_id.as_str().into(),
                    ])?,
                );
            }
        }
    }
    db.batch(stmts).await?;

    let row = db
        .prepare("SELECT * FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Created output not found"))?;
    json_response(&row_to_json(db, &row).await?, 201)
}

pub async fn update(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let existing = db
        .prepare("SELECT * FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Mailing list not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }

    let body: OutputWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid mailing list: {e}"), 400),
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Mailing list name is required.", 400);
    }
    let slug = body
        .slug
        .as_deref()
        .map(slugify)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| row_str(&existing, "slug"));
    let from_name = body
        .from_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| row_str(&existing, "from_name"));
    let from_email_raw = body
        .from_email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| row_str(&existing, "from_email"));
    let Some(from_email) = normalize_email(&from_email_raw) else {
        return json_error("invalid_email", "Invalid fromEmail address.", 400);
    };
    let reply_to = match body
        .reply_to
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match normalize_email(raw) {
            Some(v) => Some(v),
            None => return json_error("invalid_email", "Invalid replyTo address.", 400),
        },
        None => None,
    };

    let now = now_iso();
    let result = db.prepare(
        "UPDATE outputs SET name = ?, slug = ?, description = ?, from_name = ?, from_email = ?, reply_to = ?, double_optin = ?, public_signup = ?, updated_at = ? WHERE id = ?
         AND NOT EXISTS (SELECT 1 FROM issue_outputs io JOIN issues i ON i.id = io.issue_id
                         WHERE io.output_id = outputs.id AND i.status = 'sending')",
    )
    .bind(&[
        name.into(),
        slug.into(),
        body.description.trim().into(),
        from_name.into(),
        from_email.into(),
        js_opt_str(reply_to.as_deref()),
        js_bool(body.double_optin),
        js_bool(body.public_signup),
        now.into(),
        id.into(),
    ])?
    .run()
    .await?;

    if result.meta()?.and_then(|meta| meta.changes) != Some(1) {
        return json_error(
            "list_in_use",
            "A campaign is sending to this mailing list.",
            409,
        );
    }
    let row = db
        .prepare("SELECT * FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Updated output not found"))?;
    json_response(&row_to_json(db, &row).await?, 200)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let existing = db
        .prepare("SELECT org_id FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Subscriber list not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }
    let result = db
        .prepare(
            "DELETE FROM outputs WHERE id = ?1
         AND NOT EXISTS (SELECT 1 FROM issue_outputs WHERE output_id = ?1)
         AND NOT EXISTS (SELECT 1 FROM digest_outputs WHERE output_id = ?1)",
        )
        .bind(&[id.into()])?
        .run()
        .await?;
    if result.meta()?.and_then(|meta| meta.changes) != Some(1) {
        return json_error(
            "list_in_use",
            "This mailing list is used by a campaign or digest.",
            409,
        );
    }
    json_response(&serde_json::json!({ "ok": true }), 200)
}

/// `PUT /api/outputs/:id/branding`: update per-list email branding.
pub async fn update_branding(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let existing = db
        .prepare("SELECT org_id FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Subscriber list not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }
    let body: crate::email::render::EmailBranding = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid branding: {e}"), 400),
    };
    let cleaned = crate::email::render::EmailBranding {
        brand_name: body.brand_name.trim().to_string(),
        logo_url: body.logo_url.trim().to_string(),
        accent_color: body.accent_color.trim().to_string(),
        site_url: body.site_url.trim().to_string(),
        footer_text: body.footer_text.trim().to_string(),
    };
    let branding_json = serde_json::to_string(&cleaned)
        .map_err(|e| Error::from(format!("branding serialize: {e}")))?;
    db.prepare("UPDATE outputs SET branding_json = ?, updated_at = ? WHERE id = ?")
        .bind(&[branding_json.into(), now_iso().into(), id.into()])?
        .run()
        .await?;
    let row = db
        .prepare("SELECT * FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Subscriber list disappeared"))?;
    json_response(&row_to_json(db, &row).await?, 200)
}

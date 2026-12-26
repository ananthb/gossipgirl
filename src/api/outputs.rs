//! CRUD for write-only newsletter outputs (`/api/outputs`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{count_query, js_bool, js_opt_str, row_bool, row_opt_str, row_str};
use crate::helpers::{
    env_opt, generate_id, json_error, json_response, normalize_email, now_iso, slugify,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputWriteBody {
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
}

fn default_true() -> bool {
    true
}

async fn row_to_json(db: &D1Database, row: &serde_json::Value) -> Result<serde_json::Value> {
    let id = row_str(row, "id");
    let subscriber_count = count_query(
        db,
        "SELECT COUNT(*) AS cnt FROM subscriptions WHERE output_id = ? AND status = 'confirmed'",
        &[id.clone().into()],
    )
    .await?;

    Ok(serde_json::json!({
        "id": id,
        "name": row_str(row, "name"),
        "slug": row_str(row, "slug"),
        "description": row_str(row, "description"),
        "fromName": row_str(row, "from_name"),
        "fromEmail": row_str(row, "from_email"),
        "replyTo": row_opt_str(row, "reply_to"),
        "doubleOptin": row_bool(row, "double_optin"),
        "publicSignup": row_bool(row, "public_signup"),
        "subscriberCount": subscriber_count,
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    }))
}

pub async fn list(db: &D1Database, principal: &Principal) -> Result<Response> {
    let rows = db
        .prepare("SELECT * FROM outputs ORDER BY name ASC")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let mut outputs = Vec::new();
    for row in &rows {
        let id = row_str(row, "id");
        if principal.can_draft_output(&id) {
            outputs.push(row_to_json(db, row).await?);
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
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    let body: OutputWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid output payload: {e}"), 400),
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Output name is required.", 400);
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
    db.prepare(
        "INSERT INTO outputs (id, name, slug, description, from_name, from_email, reply_to, double_optin, public_signup, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        name.into(),
        slug.into(),
        body.description.trim().into(),
        from_name.into(),
        from_email.into(),
        js_opt_str(reply_to.as_deref()),
        js_bool(body.double_optin),
        js_bool(body.public_signup),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;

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
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    let existing = db
        .prepare("SELECT * FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Output not found.", 404);
    };

    let body: OutputWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid output payload: {e}"), 400),
    };
    let name = body.name.trim();
    if name.is_empty() {
        return json_error("invalid_body", "Output name is required.", 400);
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
    db.prepare(
        "UPDATE outputs SET name = ?, slug = ?, description = ?, from_name = ?, from_email = ?, reply_to = ?, double_optin = ?, public_signup = ?, updated_at = ? WHERE id = ?",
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

    let row = db
        .prepare("SELECT * FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Updated output not found"))?;
    json_response(&row_to_json(db, &row).await?, 200)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    db.prepare("DELETE FROM outputs WHERE id = ?")
        .bind(&[id.into()])?
        .run()
        .await?;
    json_response(&serde_json::json!({ "ok": true }), 200)
}

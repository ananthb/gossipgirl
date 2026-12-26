//! People management: subscribers and team user RBAC grants (`/api/people/*`).

use serde::Deserialize;
use worker::*;

use crate::auth::session::load_user_permissions;
use crate::auth::Principal;
use crate::db::{row_opt_str, row_str};
use crate::helpers::{generate_id, json_error, json_response, normalize_email, now_iso};
use crate::types::UserRole;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriberWriteBody {
    email: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    output_ids: Vec<String>,
    #[serde(default = "default_enabled")]
    status: String,
}

fn default_enabled() -> String {
    "enabled".to_string()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdatePermissionsBody {
    #[serde(default)]
    role: Option<UserRole>,
    #[serde(default)]
    input_read_ids: Vec<String>,
    #[serde(default)]
    output_draft_ids: Vec<String>,
    #[serde(default)]
    output_publish_ids: Vec<String>,
}

pub async fn list_subscribers(
    req: &Request,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    let url = req.url()?;
    let output_filter = url
        .query_pairs()
        .find(|(k, _)| k == "outputId")
        .map(|(_, v)| v.to_string());

    let rows = db
        .prepare("SELECT * FROM subscribers ORDER BY created_at DESC LIMIT 500")
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let mut subscribers = Vec::new();
    for row in &rows {
        let sid = row_str(row, "id");
        let sub_rows = db
            .prepare(
                "SELECT output_id, status, confirmed_at, unsubscribed_at FROM subscriptions WHERE subscriber_id = ?",
            )
            .bind(&[sid.clone().into()])?
            .all()
            .await?
            .results::<serde_json::Value>()?;

        if let Some(ref want) = output_filter {
            if !want.is_empty() && !sub_rows.iter().any(|s| row_str(s, "output_id") == *want) {
                continue;
            }
        }

        let subscriptions: Vec<serde_json::Value> = sub_rows
            .iter()
            .map(|s| {
                serde_json::json!({
                    "outputId": row_str(s, "output_id"),
                    "status": row_str(s, "status"),
                    "confirmedAt": row_opt_str(s, "confirmed_at"),
                    "unsubscribedAt": row_opt_str(s, "unsubscribed_at"),
                })
            })
            .collect();

        subscribers.push(serde_json::json!({
            "id": sid,
            "email": row_str(row, "email"),
            "name": row_str(row, "name"),
            "status": row_str(row, "status"),
            "subscriptions": subscriptions,
            "createdAt": row_str(row, "created_at"),
            "updatedAt": row_str(row, "updated_at"),
        }));
    }

    json_response(&serde_json::json!({ "subscribers": subscribers }), 200)
}

pub async fn upsert_subscriber(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    let body: SubscriberWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => {
            return json_error(
                "invalid_body",
                &format!("Invalid subscriber payload: {e}"),
                400,
            )
        }
    };
    let Some(email) = normalize_email(&body.email) else {
        return json_error(
            "invalid_email",
            "Please provide a valid email address.",
            400,
        );
    };
    let status = if body.status == "blocklisted" {
        "blocklisted"
    } else {
        "enabled"
    };

    let now = now_iso();
    let existing = db
        .prepare("SELECT id FROM subscribers WHERE email = ? COLLATE NOCASE")
        .bind(&[email.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;

    let id = match existing {
        Some(row) => {
            let sid = row_str(&row, "id");
            db.prepare("UPDATE subscribers SET name = ?, status = ?, updated_at = ? WHERE id = ?")
                .bind(&[
                    body.name.trim().into(),
                    status.into(),
                    now.clone().into(),
                    sid.clone().into(),
                ])?
                .run()
                .await?;
            sid
        }
        None => {
            let sid = generate_id();
            db.prepare(
                "INSERT INTO subscribers (id, email, name, status, attribs_json, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, '{}', ?, ?)",
            )
            .bind(&[
                sid.clone().into(),
                email.clone().into(),
                body.name.trim().into(),
                status.into(),
                now.clone().into(),
                now.clone().into(),
            ])?
            .run()
            .await?;
            sid
        }
    };

    for oid in &body.output_ids {
        db.prepare(
            "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at) \
             VALUES (?, ?, 'confirmed', ?, NULL, ?, ?) \
             ON CONFLICT(subscriber_id, output_id) DO UPDATE SET status = 'confirmed', confirmed_at = COALESCE(subscriptions.confirmed_at, excluded.confirmed_at), unsubscribed_at = NULL, updated_at = excluded.updated_at",
        )
        .bind(&[
            id.clone().into(),
            oid.clone().into(),
            now.clone().into(),
            now.clone().into(),
            now.clone().into(),
        ])?
        .run()
        .await?;
    }

    json_response(
        &serde_json::json!({
            "id": id,
            "email": email,
            "name": body.name.trim(),
            "status": status,
            "outputIds": body.output_ids,
        }),
        201,
    )
}

pub async fn delete_subscriber(
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    db.prepare("DELETE FROM subscribers WHERE id = ?")
        .bind(&[id.into()])?
        .run()
        .await?;
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn list_users(db: &D1Database, principal: &Principal) -> Result<Response> {
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    let rows = db
        .prepare(
            "SELECT id, email, name, role, created_at, updated_at FROM users ORDER BY email ASC",
        )
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let mut users = Vec::new();
    for row in &rows {
        let uid = row_str(row, "id");
        let perms = load_user_permissions(db, &uid).await?;
        users.push(serde_json::json!({
            "id": uid,
            "email": row_str(row, "email"),
            "name": row_opt_str(row, "name"),
            "role": row_str(row, "role"),
            "permissions": perms,
            "createdAt": row_str(row, "created_at"),
            "updatedAt": row_str(row, "updated_at"),
        }));
    }

    json_response(&serde_json::json!({ "users": users }), 200)
}

pub async fn update_user_permissions(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    user_id: &str,
) -> Result<Response> {
    if let Err(e) = principal.require_admin() {
        return e.into_response();
    }
    let exists = db
        .prepare("SELECT id FROM users WHERE id = ?")
        .bind(&[user_id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .is_some();
    if !exists {
        return json_error("not_found", "User not found.", 404);
    }

    let body: UpdatePermissionsBody = match req.json().await {
        Ok(b) => b,
        Err(e) => {
            return json_error(
                "invalid_body",
                &format!("Invalid permissions payload: {e}"),
                400,
            )
        }
    };

    if let Some(role) = body.role {
        let now = now_iso();
        db.prepare("UPDATE users SET role = ?, updated_at = ? WHERE id = ?")
            .bind(&[role.as_db().into(), now.into(), user_id.into()])?
            .run()
            .await?;
    }

    db.prepare("DELETE FROM input_permissions WHERE user_id = ?")
        .bind(&[user_id.into()])?
        .run()
        .await?;
    for input_id in &body.input_read_ids {
        db.prepare(
            "INSERT INTO input_permissions (user_id, input_id, can_read) VALUES (?, ?, 1) \
             ON CONFLICT(user_id, input_id) DO UPDATE SET can_read = 1",
        )
        .bind(&[user_id.into(), input_id.clone().into()])?
        .run()
        .await?;
    }

    db.prepare("DELETE FROM output_permissions WHERE user_id = ?")
        .bind(&[user_id.into()])?
        .run()
        .await?;

    let mut all_output_ids: Vec<String> = body.output_draft_ids.clone();
    for oid in &body.output_publish_ids {
        if !all_output_ids.iter().any(|existing| existing == oid) {
            all_output_ids.push(oid.clone());
        }
    }
    for oid in &all_output_ids {
        let can_draft = if body.output_draft_ids.iter().any(|x| x == oid) {
            1.0
        } else {
            0.0
        };
        let can_publish = if body.output_publish_ids.iter().any(|x| x == oid) {
            1.0
        } else {
            0.0
        };
        db.prepare(
            "INSERT INTO output_permissions (user_id, output_id, can_draft, can_publish) VALUES (?, ?, ?, ?)",
        )
        .bind(&[user_id.into(), oid.clone().into(), can_draft.into(), can_publish.into()])?
        .run()
        .await?;
    }

    let perms = load_user_permissions(db, user_id).await?;
    json_response(
        &serde_json::json!({ "ok": true, "userId": user_id, "permissions": perms }),
        200,
    )
}

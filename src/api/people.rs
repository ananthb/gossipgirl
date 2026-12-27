//! People management: org-scoped subscribers and unified team user grants (`/api/people/*`).

use serde::Deserialize;
use worker::*;

use crate::auth::session::load_user_permissions;
use crate::auth::{rbac::RbacError, Principal};
use crate::db::{
    js_bool, lists_single_org, query_param, resolve_admin_org_id, row_opt_str, row_str,
};
use crate::helpers::{
    generate_id, json_error, json_response, normalize_email, normalize_phone, now_iso,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriberWriteBody {
    #[serde(default)]
    org_id: Option<String>,
    #[serde(default)]
    email: String,
    #[serde(default)]
    whatsapp: String,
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
    org_admin_ids: Option<Vec<String>>,
    #[serde(default)]
    org_billing_ids: Option<Vec<String>>,
    #[serde(default)]
    input_read_ids: Vec<String>,
    #[serde(default)]
    output_draft_ids: Vec<String>,
    #[serde(default)]
    output_publish_ids: Vec<String>,
    subscriber_manage_ids: Option<Vec<String>>,
}

pub async fn list_subscribers(
    req: &Request,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let org_filter = query_param(req, "orgId").unwrap_or_default();
    let output_filter = query_param(req, "outputId").unwrap_or_default();

    if !output_filter.is_empty() {
        let out_row = db
            .prepare("SELECT org_id FROM outputs WHERE id = ?")
            .bind(&[output_filter.as_str().into()])?
            .first::<serde_json::Value>(None)
            .await?;
        let Some(out_row) = out_row else {
            return json_error("not_found", "Subscriber list not found.", 404);
        };
        if !principal.can_manage_subscribers(&output_filter, &row_str(&out_row, "org_id")) {
            return RbacError::SubscriberManageDenied.into_response();
        }
    }
    if !principal.is_any_org_admin() && principal.permissions.subscriber_manage_ids.is_empty() {
        return RbacError::SubscriberManageDenied.into_response();
    }

    let rows = db
        .prepare(
            "SELECT s.id, s.org_id, COALESCE(s.email, '') AS email, s.name, s.status, s.created_at, s.updated_at,
                    (SELECT json_group_array(json_object(
                        'id', ep.id, 'channel', ep.channel, 'address', ep.address, 'status', ep.status))
                     FROM subscriber_endpoints ep
                     WHERE ep.subscriber_id = s.id) AS endpoints,
                    (SELECT json_group_array(json_object(
                        'endpointId', es.endpoint_id, 'channel', ep.channel, 'address', ep.address,
                        'outputId', es.output_id, 'status', es.status,
                        'confirmedAt', es.confirmed_at, 'unsubscribedAt', es.unsubscribed_at))
                     FROM endpoint_subscriptions es
                     JOIN subscriber_endpoints ep ON ep.id = es.endpoint_id
                     WHERE es.subscriber_id = s.id AND (?2 = '' OR es.output_id = ?2)
                       AND (
                           EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = s.org_id AND op.can_admin = 1)
                           OR EXISTS (SELECT 1 FROM output_permissions p WHERE p.user_id = ?1 AND p.output_id = es.output_id AND p.can_manage_subscribers = 1)
                       )) AS memberships
             FROM subscribers s
             WHERE (?3 = '' OR s.org_id = ?3)
               AND (
                   (?2 = '' AND EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = s.org_id AND op.can_admin = 1))
                   OR EXISTS (
                       SELECT 1 FROM endpoint_subscriptions es
                       WHERE es.subscriber_id = s.id AND (?2 = '' OR es.output_id = ?2)
                         AND (
                             EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = s.org_id AND op.can_admin = 1)
                             OR EXISTS (SELECT 1 FROM output_permissions p WHERE p.user_id = ?1 AND p.output_id = es.output_id AND p.can_manage_subscribers = 1)
                         )
                   )
               )
             ORDER BY s.created_at DESC LIMIT 500",
        )
        .bind(&[
            principal.user.id.clone().into(),
            output_filter.into(),
            org_filter.into(),
        ])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let mut subscribers = Vec::new();
    for row in &rows {
        let sid = row_str(row, "id");
        let endpoints: Vec<serde_json::Value> =
            serde_json::from_str(&row_str(row, "endpoints")).unwrap_or_default();
        let subscriptions: Vec<serde_json::Value> =
            serde_json::from_str(&row_str(row, "memberships")).unwrap_or_default();
        let whatsapp = endpoints
            .iter()
            .find(|e| e.get("channel").and_then(|c| c.as_str()) == Some("whatsapp"))
            .and_then(|e| e.get("address").and_then(|a| a.as_str()))
            .unwrap_or("")
            .to_string();
        subscribers.push(serde_json::json!({
            "id": sid,
            "orgId": row_str(row, "org_id"),
            "email": row_str(row, "email"),
            "whatsapp": whatsapp,
            "endpoints": endpoints,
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
    let email = if body.email.trim().is_empty() {
        None
    } else {
        match normalize_email(&body.email) {
            Some(e) => Some(e),
            None => {
                return json_error(
                    "invalid_email",
                    "Please provide a valid email address.",
                    400,
                )
            }
        }
    };
    let whatsapp = if !cfg!(feature = "whatsapp") || body.whatsapp.trim().is_empty() {
        None
    } else {
        match normalize_phone(&body.whatsapp) {
            Some(p) => Some(p),
            None => {
                return json_error(
                    "invalid_phone",
                    "Please provide a valid WhatsApp phone number in international format (e.g. +919876543210).",
                    400,
                )
            }
        }
    };
    if email.is_none() && whatsapp.is_none() {
        return json_error(
            "invalid_body",
            "Please provide an email address, a WhatsApp number, or both.",
            400,
        );
    }

    let org_id = if !body.output_ids.is_empty() {
        let Some(oid) = lists_single_org(db, &body.output_ids).await? else {
            return json_error(
                "invalid_list",
                "All selected lists must exist and belong to the same org.",
                400,
            );
        };
        oid
    } else {
        match resolve_admin_org_id(principal, body.org_id.as_deref()) {
            Ok(oid) => oid,
            Err(msg) => return json_error("invalid_org", msg, 400),
        }
    };

    let is_org_admin = principal.can_admin_org(&org_id);
    if body.output_ids.is_empty() && !is_org_admin {
        return RbacError::SubscriberManageDenied.into_response();
    }
    if !body
        .output_ids
        .iter()
        .all(|id| principal.can_manage_subscribers(id, &org_id))
        || (!is_org_admin && body.status != "enabled")
    {
        return RbacError::SubscriberManageDenied.into_response();
    }

    let status = if body.status == "blocklisted" {
        "blocklisted"
    } else {
        "enabled"
    };
    let now = now_iso();

    let mut existing_sub_id: Option<String> = None;
    if let Some(ref em) = email {
        if let Some(row) = db
            .prepare(
                "SELECT subscriber_id FROM subscriber_endpoints WHERE org_id = ? AND channel = 'email' AND address = ? COLLATE NOCASE",
            )
            .bind(&[org_id.as_str().into(), em.as_str().into()])?
            .first::<serde_json::Value>(None)
            .await?
        {
            existing_sub_id = row_opt_str(&row, "subscriber_id");
        }
    }
    if existing_sub_id.is_none() {
        if let Some(ref wa) = whatsapp {
            if let Some(row) = db
                .prepare(
                    "SELECT subscriber_id FROM subscriber_endpoints WHERE org_id = ? AND channel = 'whatsapp' AND address = ? COLLATE NOCASE",
                )
                .bind(&[org_id.as_str().into(), wa.as_str().into()])?
                .first::<serde_json::Value>(None)
                .await?
            {
                existing_sub_id = row_opt_str(&row, "subscriber_id");
            }
        }
    }

    let sub_id = existing_sub_id.clone().unwrap_or_else(generate_id);
    let mut statements = Vec::new();
    let email_js = match &email {
        Some(e) => e.as_str().into(),
        None => wasm_bindgen::JsValue::NULL,
    };
    if existing_sub_id.is_none() {
        statements.push(
            db.prepare(
                "INSERT INTO subscribers (id, org_id, email, name, status, attribs_json, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, '{}', ?, ?)",
            )
            .bind(&[
                sub_id.as_str().into(),
                org_id.as_str().into(),
                email_js,
                body.name.trim().into(),
                status.into(),
                now.as_str().into(),
                now.as_str().into(),
            ])?,
        );
    } else if is_org_admin {
        statements.push(
            db.prepare(
                "UPDATE subscribers SET email = COALESCE(?, email), name = ?, status = ?, updated_at = ? WHERE id = ?",
            )
            .bind(&[
                email_js,
                body.name.trim().into(),
                status.into(),
                now.as_str().into(),
                sub_id.as_str().into(),
            ])?,
        );
    }

    let ep_status = if status == "blocklisted" {
        "opted_out"
    } else {
        "active"
    };
    let mut active_endpoints: Vec<(String, String)> = Vec::new();
    if let Some(ref em) = email {
        let ep_id = format!("ep:email:{sub_id}");
        statements.push(
            db.prepare(
                "INSERT INTO subscriber_endpoints (id, org_id, subscriber_id, channel, address, status, verified_at, meta_json, created_at, updated_at)
                 VALUES (?, ?, ?, 'email', ?, ?, ?, '{}', ?, ?)
                 ON CONFLICT(org_id, channel, address) DO UPDATE SET
                     status = CASE WHEN ? THEN excluded.status ELSE subscriber_endpoints.status END,
                     updated_at = excluded.updated_at",
            )
            .bind(&[
                ep_id.as_str().into(),
                org_id.as_str().into(),
                sub_id.as_str().into(),
                em.as_str().into(),
                ep_status.into(),
                now.as_str().into(),
                now.as_str().into(),
                now.as_str().into(),
                js_bool(is_org_admin),
            ])?,
        );
        active_endpoints.push(("email".to_string(), em.clone()));
    }
    if let Some(ref wa) = whatsapp {
        let ep_id = format!("ep:whatsapp:{sub_id}");
        statements.push(
            db.prepare(
                "INSERT INTO subscriber_endpoints (id, org_id, subscriber_id, channel, address, status, verified_at, meta_json, created_at, updated_at)
                 VALUES (?, ?, ?, 'whatsapp', ?, ?, ?, '{}', ?, ?)
                 ON CONFLICT(org_id, channel, address) DO UPDATE SET
                     status = CASE WHEN ? THEN excluded.status ELSE subscriber_endpoints.status END,
                     updated_at = excluded.updated_at",
            )
            .bind(&[
                ep_id.as_str().into(),
                org_id.as_str().into(),
                sub_id.as_str().into(),
                wa.as_str().into(),
                ep_status.into(),
                now.as_str().into(),
                now.as_str().into(),
                now.as_str().into(),
                js_bool(is_org_admin),
            ])?,
        );
        active_endpoints.push(("whatsapp".to_string(), wa.clone()));
    }

    for oid in &body.output_ids {
        for (ch, addr) in &active_endpoints {
            statements.push(
                db.prepare(
                    "INSERT INTO endpoint_subscriptions (endpoint_id, subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at)
                     VALUES (
                         (SELECT id FROM subscriber_endpoints WHERE org_id = ? AND channel = ? AND address = ? COLLATE NOCASE),
                         ?, ?, 'confirmed', ?, NULL, ?, ?
                     )
                     ON CONFLICT(endpoint_id, output_id) DO UPDATE SET
                         status = 'confirmed',
                         confirmed_at = COALESCE(endpoint_subscriptions.confirmed_at, excluded.confirmed_at),
                         unsubscribed_at = NULL,
                         updated_at = excluded.updated_at",
                )
                .bind(&[
                    org_id.as_str().into(),
                    ch.as_str().into(),
                    addr.as_str().into(),
                    sub_id.as_str().into(),
                    oid.as_str().into(),
                    now.as_str().into(),
                    now.as_str().into(),
                    now.as_str().into(),
                ])?,
            );
        }
        if email.is_some() {
            statements.push(
                db.prepare(
                    "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at)
                     VALUES (?, ?, 'confirmed', ?, NULL, ?, ?)
                     ON CONFLICT(subscriber_id, output_id) DO UPDATE SET
                         status = 'confirmed',
                         confirmed_at = COALESCE(subscriptions.confirmed_at, excluded.confirmed_at),
                         unsubscribed_at = NULL,
                         updated_at = excluded.updated_at",
                )
                .bind(&[
                    sub_id.as_str().into(),
                    oid.as_str().into(),
                    now.as_str().into(),
                    now.as_str().into(),
                    now.as_str().into(),
                ])?,
            );
        }
    }
    db.batch(statements).await?;

    json_response(
        &serde_json::json!({
            "id": sub_id,
            "orgId": org_id,
            "email": email.unwrap_or_default(),
            "whatsapp": whatsapp.unwrap_or_default(),
            "name": body.name.trim(),
            "status": status,
            "outputIds": body.output_ids,
        }),
        201,
    )
}

pub async fn unsubscribe(
    db: &D1Database,
    principal: &Principal,
    subscriber_id: &str,
    output_id: &str,
) -> Result<Response> {
    let out = db
        .prepare("SELECT org_id FROM outputs WHERE id = ?")
        .bind(&[output_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(out) = out else {
        return json_error("not_found", "Subscriber list not found.", 404);
    };
    if !principal.can_manage_subscribers(output_id, &row_str(&out, "org_id")) {
        return RbacError::SubscriberManageDenied.into_response();
    }
    let now = now_iso();
    db.batch(vec![
        db.prepare(
            "UPDATE endpoint_subscriptions SET status = 'unsubscribed', unsubscribed_at = ?1, updated_at = ?1
              WHERE subscriber_id = ?2 AND output_id = ?3 AND status <> 'unsubscribed'",
        )
        .bind(&[now.clone().into(), subscriber_id.into(), output_id.into()])?,
        db.prepare(
            "UPDATE subscriptions SET status = 'unsubscribed', unsubscribed_at = ?1, updated_at = ?1
              WHERE subscriber_id = ?2 AND output_id = ?3 AND status <> 'unsubscribed'",
        )
        .bind(&[now.into(), subscriber_id.into(), output_id.into()])?,
    ])
    .await?;
    json_response(&serde_json::json!({"ok": true}), 200)
}

pub async fn delete_subscriber(
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let existing = db
        .prepare("SELECT org_id FROM subscribers WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Subscriber not found.", 404);
    };
    if let Err(e) = principal.require_org_admin(&row_str(&existing, "org_id")) {
        return e.into_response();
    }
    db.prepare("DELETE FROM subscribers WHERE id = ?")
        .bind(&[id.into()])?
        .run()
        .await?;
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn list_users(db: &D1Database, principal: &Principal) -> Result<Response> {
    if !principal.is_any_org_admin() {
        return RbacError::OrgAdminRequired.into_response();
    }
    let rows = db
        .prepare("SELECT id, email, name, created_at, updated_at FROM users ORDER BY email ASC")
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let mut users = Vec::new();
    for row in &rows {
        let uid = row_str(row, "id");
        let perms = load_user_permissions(db, &uid).await?;
        let is_admin = !perms.org_admin_ids.is_empty();
        users.push(serde_json::json!({
            "id": uid,
            "email": row_str(row, "email"),
            "name": row_opt_str(row, "name"),
            "isAdmin": is_admin,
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
    if !principal.is_any_org_admin() {
        return RbacError::OrgAdminRequired.into_response();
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

    let current_perms = load_user_permissions(db, user_id).await?;
    let admin_orgs_json = serde_json::to_string(&principal.permissions.org_admin_ids)?;
    let subscriber_ids = body
        .subscriber_manage_ids
        .unwrap_or_else(|| current_perms.subscriber_manage_ids.clone());
    let now = now_iso();

    let mut statements = Vec::new();

    // Only modify org_permissions for orgs the caller administers.
    if body.org_admin_ids.is_some() || body.org_billing_ids.is_some() {
        let req_admins = body
            .org_admin_ids
            .unwrap_or_else(|| current_perms.org_admin_ids.clone());
        let req_billing = body
            .org_billing_ids
            .unwrap_or_else(|| current_perms.org_billing_ids.clone());
        statements.push(
            db.prepare(
                "DELETE FROM org_permissions
                 WHERE user_id = ? AND org_id IN (SELECT value FROM json_each(?))",
            )
            .bind(&[user_id.into(), admin_orgs_json.as_str().into()])?,
        );
        for oid in &principal.permissions.org_admin_ids {
            let ca = req_admins.iter().any(|x| x == oid);
            let cb = ca || req_billing.iter().any(|x| x == oid);
            if ca || cb {
                statements.push(
                    db.prepare(
                        "INSERT INTO org_permissions (user_id, org_id, can_admin, can_billing, created_at, updated_at)
                         VALUES (?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&[
                        user_id.into(),
                        oid.as_str().into(),
                        js_bool(ca),
                        js_bool(cb),
                        now.as_str().into(),
                        now.as_str().into(),
                    ])?,
                );
            }
        }
    }

    // Only modify input_permissions for inputs belonging to orgs the caller administers.
    statements.push(
        db.prepare(
            "DELETE FROM input_permissions
             WHERE user_id = ? AND input_id IN (
                 SELECT id FROM inputs WHERE org_id IN (SELECT value FROM json_each(?))
             )",
        )
        .bind(&[user_id.into(), admin_orgs_json.as_str().into()])?,
    );
    for input_id in &body.input_read_ids {
        statements.push(
            db.prepare(
                "INSERT INTO input_permissions (user_id, input_id, can_read)
                 SELECT ?1, id, 1 FROM inputs
                 WHERE id = ?2 AND org_id IN (SELECT value FROM json_each(?3))
                 ON CONFLICT(user_id, input_id) DO UPDATE SET can_read = 1",
            )
            .bind(&[
                user_id.into(),
                input_id.clone().into(),
                admin_orgs_json.as_str().into(),
            ])?,
        );
    }

    // Only modify output_permissions for outputs belonging to orgs the caller administers.
    statements.push(
        db.prepare(
            "DELETE FROM output_permissions
             WHERE user_id = ? AND output_id IN (
                 SELECT id FROM outputs WHERE org_id IN (SELECT value FROM json_each(?))
             )",
        )
        .bind(&[user_id.into(), admin_orgs_json.as_str().into()])?,
    );
    let all_output_ids: std::collections::BTreeSet<_> = body
        .output_draft_ids
        .iter()
        .chain(&body.output_publish_ids)
        .chain(&subscriber_ids)
        .collect();
    for oid in all_output_ids {
        statements.push(
            db.prepare(
                "INSERT INTO output_permissions (user_id, output_id, can_draft, can_publish, can_manage_subscribers)
                 SELECT ?1, id, ?3, ?4, ?5 FROM outputs
                 WHERE id = ?2 AND org_id IN (SELECT value FROM json_each(?6))",
            )
            .bind(&[
                user_id.into(),
                oid.clone().into(),
                js_bool(body.output_draft_ids.contains(oid)),
                js_bool(body.output_publish_ids.contains(oid)),
                js_bool(subscriber_ids.contains(oid)),
                admin_orgs_json.as_str().into(),
            ])?,
        );
    }

    db.batch(statements).await?;
    let perms = load_user_permissions(db, user_id).await?;
    json_response(
        &serde_json::json!({ "ok": true, "userId": user_id, "permissions": perms }),
        200,
    )
}

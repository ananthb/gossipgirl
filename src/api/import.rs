//! Admin-only Listmonk JSON importer (`POST /api/import/listmonk`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{js_bool, js_opt_str};
use crate::helpers::{generate_id, json_error, json_response, normalize_email, now_iso, slugify};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportListmonkBody {
    #[serde(default)]
    org_id: Option<String>,
    #[serde(default)]
    lists: Vec<ImportList>,
    #[serde(default)]
    subscribers: Vec<ImportSubscriber>,
    #[serde(default)]
    campaigns: Vec<ImportCampaign>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportList {
    id: String,
    name: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    description: String,
    from_name: String,
    from_email: String,
    #[serde(default)]
    reply_to: Option<String>,
    #[serde(default = "default_true")]
    double_optin: bool,
    #[serde(default = "default_true")]
    public_signup: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportSubscriber {
    email: String,
    #[serde(default)]
    name: String,
    #[serde(default = "default_enabled")]
    status: String,
    #[serde(default)]
    attribs: serde_json::Value,
    #[serde(default)]
    subscriptions: Vec<ImportSubscription>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportSubscription {
    output_id: String,
    #[serde(default = "default_confirmed")]
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportCampaign {
    #[serde(default)]
    id: Option<String>,
    output_ids: Vec<String>,
    subject: String,
    #[serde(default)]
    body_markdown: String,
    #[serde(default)]
    body_html: Option<String>,
    #[serde(default = "default_sent")]
    status: String,
    #[serde(default)]
    sent_at: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_enabled() -> String {
    "enabled".to_string()
}

fn default_confirmed() -> String {
    "confirmed".to_string()
}

fn default_sent() -> String {
    "sent".to_string()
}

pub async fn import_listmonk(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let body: ImportListmonkBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid import JSON: {e}"), 400),
    };
    let org_id = match crate::db::resolve_admin_org_id(principal, body.org_id.as_deref()) {
        Ok(id) => id,
        Err(msg) => return json_error("invalid_org", msg, 400),
    };
    if let Err(e) = principal.require_org_admin(&org_id) {
        return e.into_response();
    }

    let now = now_iso();
    let mut lists_imported = 0usize;
    let mut subs_imported = 0usize;
    let mut memberships_imported = 0usize;
    let mut campaigns_imported = 0usize;

    for list in &body.lists {
        let id = list.id.trim();
        let name = list.name.trim();
        let Some(from_email) = normalize_email(&list.from_email) else {
            return json_error(
                "invalid_email",
                &format!("Invalid fromEmail for list '{name}'"),
                400,
            );
        };
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let slug = list
            .slug
            .as_deref()
            .map(slugify)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| slugify(name));
        let acct_id = format!("acct:email:{id}");
        let cfg = serde_json::json!({
            "fromName": list.from_name.trim(),
            "fromEmail": from_email,
            "replyTo": list.reply_to.clone().unwrap_or_default(),
        })
        .to_string();

        let existing_output = db
            .prepare("SELECT org_id FROM outputs WHERE id = ?")
            .bind(&[id.into()])?
            .first::<serde_json::Value>(None)
            .await?;
        if let Some(row) = existing_output {
            if crate::db::row_str(&row, "org_id") != org_id {
                return json_error(
                    "forbidden",
                    &format!("List ID '{id}' belongs to another organization."),
                    403,
                );
            }
        }
        let existing_acct = db
            .prepare("SELECT org_id FROM accounts WHERE id = ?")
            .bind(&[acct_id.as_str().into()])?
            .first::<serde_json::Value>(None)
            .await?;
        if let Some(row) = existing_acct {
            if crate::db::row_str(&row, "org_id") != org_id {
                return json_error(
                    "forbidden",
                    &format!("Sender account ID '{acct_id}' belongs to another organization."),
                    403,
                );
            }
        }

        db.batch(vec![
            db.prepare(
                "INSERT INTO outputs (id, org_id, name, slug, description, from_name, from_email, reply_to, double_optin, public_signup, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                     name = excluded.name,
                     description = excluded.description,
                     from_name = excluded.from_name,
                     from_email = excluded.from_email,
                     reply_to = excluded.reply_to,
                     double_optin = excluded.double_optin,
                     public_signup = excluded.public_signup,
                     updated_at = excluded.updated_at",
            )
            .bind(&[
                id.into(),
                org_id.as_str().into(),
                name.into(),
                slug.into(),
                list.description.trim().into(),
                list.from_name.trim().into(),
                from_email.clone().into(),
                js_opt_str(list.reply_to.as_deref()),
                js_bool(list.double_optin),
                js_bool(list.public_signup),
                now.as_str().into(),
                now.as_str().into(),
            ])?,
            db.prepare(
                "INSERT INTO accounts (id, org_id, name, channel, provider, delivery_mode, external_id, display_address, config_json, secret_encrypted, enabled, status, created_at, updated_at)
                 VALUES (?, ?, ?, 'email', 'cloudflare_email', 'direct', NULL, ?, ?, NULL, 1, 'active', ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                     name = excluded.name,
                     display_address = excluded.display_address,
                     config_json = excluded.config_json,
                     updated_at = excluded.updated_at",
            )
            .bind(&[
                acct_id.as_str().into(),
                org_id.as_str().into(),
                format!("{name} (Email)").into(),
                from_email.into(),
                cfg.clone().into(),
                now.as_str().into(),
                now.as_str().into(),
            ])?,
            db.prepare(
                "INSERT INTO output_accounts (output_id, account_id, channel, config_json, created_at)
                 VALUES (?, ?, 'email', ?, ?)
                 ON CONFLICT(output_id, account_id) DO UPDATE SET config_json = excluded.config_json",
            )
            .bind(&[id.into(), acct_id.as_str().into(), cfg.into(), now.as_str().into()])?,
        ])
        .await?;
        lists_imported += 1;
    }

    let org_output_rows = db
        .prepare("SELECT id FROM outputs WHERE org_id = ?")
        .bind(&[org_id.as_str().into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let org_output_ids: std::collections::HashSet<String> = org_output_rows
        .iter()
        .map(|r| crate::db::row_str(r, "id"))
        .collect();

    for sub in &body.subscribers {
        let Some(email) = normalize_email(&sub.email) else {
            continue;
        };
        let status = if sub.status == "blocklisted" {
            "blocklisted"
        } else {
            "enabled"
        };
        let attribs_json = if sub.attribs.is_object() {
            sub.attribs.to_string()
        } else {
            "{}".to_string()
        };
        let new_id = generate_id();
        let mut stmts = vec![db
            .prepare(
                "INSERT INTO subscribers (id, org_id, email, name, status, attribs_json, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(org_id, email) DO UPDATE SET
                     name = CASE WHEN excluded.name != '' THEN excluded.name ELSE subscribers.name END,
                     status = excluded.status,
                     attribs_json = excluded.attribs_json,
                     updated_at = excluded.updated_at",
            )
            .bind(&[
                new_id.as_str().into(),
                org_id.as_str().into(),
                email.as_str().into(),
                sub.name.trim().into(),
                status.into(),
                attribs_json.into(),
                now.as_str().into(),
                now.as_str().into(),
            ])?];
        for m in &sub.subscriptions {
            let oid = m.output_id.trim();
            if oid.is_empty() || !org_output_ids.contains(oid) {
                continue;
            }
            let st = match m.status.as_str() {
                "confirmed" | "unconfirmed" | "unsubscribed" => m.status.as_str(),
                _ => "confirmed",
            };
            let confirmed_at = if st == "confirmed" {
                Some(now.as_str())
            } else {
                None
            };
            let unsub_at = if st == "unsubscribed" {
                Some(now.as_str())
            } else {
                None
            };
            stmts.push(
                db.prepare(
                    "INSERT INTO subscriptions (subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at)
                     VALUES ((SELECT id FROM subscribers WHERE org_id = ? AND email = ? COLLATE NOCASE), ?, ?, ?, ?, ?, ?)
                     ON CONFLICT(subscriber_id, output_id) DO UPDATE SET
                         status = excluded.status,
                         confirmed_at = COALESCE(subscriptions.confirmed_at, excluded.confirmed_at),
                         unsubscribed_at = excluded.unsubscribed_at,
                         updated_at = excluded.updated_at",
                )
                .bind(&[
                    org_id.as_str().into(),
                    email.as_str().into(),
                    oid.into(),
                    st.into(),
                    js_opt_str(confirmed_at),
                    js_opt_str(unsub_at),
                    now.as_str().into(),
                    now.as_str().into(),
                ])?,
            );
            memberships_imported += 1;
        }
        db.batch(stmts).await?;
        subs_imported += 1;
    }

    for camp in &body.campaigns {
        let valid_output_ids: Vec<&str> = camp
            .output_ids
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|oid| !oid.is_empty() && org_output_ids.contains(*oid))
            .collect();
        if valid_output_ids.is_empty() || camp.subject.trim().is_empty() {
            continue;
        }
        let cid = camp
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(generate_id);
        let st = match camp.status.as_str() {
            "draft" | "scheduled" | "sending" | "sent" | "failed" => camp.status.as_str(),
            _ => "sent",
        };
        let mut stmts = vec![db
            .prepare(
                "INSERT OR IGNORE INTO issues (id, org_id, output_id, digest_id, subject, body_markdown, body_html, status, created_by, total_count, sent_count, failed_count, sent_at, created_at, updated_at)
                 VALUES (?, ?, ?, NULL, ?, ?, ?, ?, ?, 0, 0, 0, ?, ?, ?)",
            )
            .bind(&[
                cid.as_str().into(),
                org_id.as_str().into(),
                valid_output_ids[0].into(),
                camp.subject.trim().into(),
                camp.body_markdown.as_str().into(),
                js_opt_str(camp.body_html.as_deref()),
                st.into(),
                principal.user.id.as_str().into(),
                js_opt_str(camp.sent_at.as_deref()),
                now.as_str().into(),
                now.as_str().into(),
            ])?];
        for oid in &valid_output_ids {
            stmts.push(
                db.prepare(
                    "INSERT OR IGNORE INTO issue_outputs (issue_id, output_id)
                     SELECT ?, ? WHERE EXISTS (SELECT 1 FROM issues WHERE id = ? AND org_id = ?)",
                )
                .bind(&[
                    cid.as_str().into(),
                    (*oid).into(),
                    cid.as_str().into(),
                    org_id.as_str().into(),
                ])?,
            );
        }
        db.batch(stmts).await?;
        campaigns_imported += 1;
    }

    json_response(
        &serde_json::json!({
            "ok": true,
            "lists": lists_imported,
            "subscribers": subs_imported,
            "memberships": memberships_imported,
            "campaigns": campaigns_imported,
        }),
        200,
    )
}

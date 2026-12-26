//! Newsletter issues CRUD, test-send, and publish fan-out (`/api/issues`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{js_opt_str, row_i64, row_opt_str, row_str};
use crate::email::render::{markdown_to_html, wrap_html, wrap_text, EmailFooter};
use crate::email::{format_from, CloudflareEmailTransport, EmailTransport, OutboundEmail};
use crate::helpers::{
    app_name, env_opt, generate_id, json_error, json_response, normalize_email, now_iso,
    public_base_url,
};
use crate::queue::send::enqueue_issue_deliveries;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueWriteBody {
    output_id: String,
    subject: String,
    #[serde(default)]
    body_markdown: String,
    #[serde(default)]
    body_html: Option<String>,
}

#[derive(Deserialize)]
struct TestSendBody {
    #[serde(default)]
    to: Option<String>,
}

fn row_to_json(row: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "id": row_str(row, "id"),
        "outputId": row_str(row, "output_id"),
        "digestId": row_opt_str(row, "digest_id"),
        "subject": row_str(row, "subject"),
        "bodyMarkdown": row_str(row, "body_markdown"),
        "bodyHtml": row_opt_str(row, "body_html"),
        "status": row_str(row, "status"),
        "createdBy": row_opt_str(row, "created_by"),
        "totalCount": row_i64(row, "total_count"),
        "sentCount": row_i64(row, "sent_count"),
        "failedCount": row_i64(row, "failed_count"),
        "sentAt": row_opt_str(row, "sent_at"),
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    })
}

pub async fn list(req: &Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let url = req.url()?;
    let mut filter_output = None;
    let mut filter_status = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "outputId" => filter_output = Some(v.to_string()),
            "status" => filter_status = Some(v.to_string()),
            _ => {}
        }
    }

    let rows = db
        .prepare("SELECT * FROM issues ORDER BY created_at DESC LIMIT 200")
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let issues: Vec<serde_json::Value> = rows
        .iter()
        .filter(|r| {
            let oid = row_str(r, "output_id");
            if !principal.can_draft_output(&oid) {
                return false;
            }
            if let Some(ref want) = filter_output {
                if !want.is_empty() && &oid != want {
                    return false;
                }
            }
            if let Some(ref want) = filter_status {
                if !want.is_empty() && row_str(r, "status") != *want {
                    return false;
                }
            }
            true
        })
        .map(row_to_json)
        .collect();

    json_response(&serde_json::json!({ "issues": issues }), 200)
}

pub async fn create(mut req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let body: IssueWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid issue payload: {e}"), 400),
    };
    if let Err(e) = principal.require_output_draft(&body.output_id) {
        return e.into_response();
    }
    if body.subject.trim().is_empty() {
        return json_error("invalid_body", "Subject is required.", 400);
    }

    let exists = db
        .prepare("SELECT id FROM outputs WHERE id = ?")
        .bind(&[body.output_id.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?
        .is_some();
    if !exists {
        return json_error("not_found", "Target output not found.", 404);
    }

    let id = generate_id();
    let now = now_iso();
    db.prepare(
        "INSERT INTO issues (id, output_id, digest_id, subject, body_markdown, body_html, status, created_by, total_count, sent_count, failed_count, sent_at, created_at, updated_at) \
         VALUES (?, ?, NULL, ?, ?, ?, 'draft', ?, 0, 0, 0, NULL, ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        body.output_id.into(),
        body.subject.trim().into(),
        body.body_markdown.into(),
        js_opt_str(body.body_html.as_deref()),
        principal.user.id.clone().into(),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Created issue not found"))?;
    json_response(&row_to_json(&row), 201)
}

pub async fn update(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let existing = db
        .prepare("SELECT * FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Issue not found.", 404);
    };
    let current_output_id = row_str(&existing, "output_id");
    if let Err(e) = principal.require_output_draft(&current_output_id) {
        return e.into_response();
    }
    let status = row_str(&existing, "status");
    if matches!(status.as_str(), "sending" | "sent") {
        return json_error(
            "issue_locked",
            "Sent or sending issues cannot be edited.",
            409,
        );
    }

    let body: IssueWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid issue payload: {e}"), 400),
    };
    if let Err(e) = principal.require_output_draft(&body.output_id) {
        return e.into_response();
    }
    if body.subject.trim().is_empty() {
        return json_error("invalid_body", "Subject is required.", 400);
    }

    let now = now_iso();
    db.prepare(
        "UPDATE issues SET output_id = ?, subject = ?, body_markdown = ?, body_html = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&[
        body.output_id.into(),
        body.subject.trim().into(),
        body.body_markdown.into(),
        js_opt_str(body.body_html.as_deref()),
        now.into(),
        id.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Updated issue not found"))?;
    json_response(&row_to_json(&row), 200)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let existing = db
        .prepare("SELECT output_id, status FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Issue not found.", 404);
    };
    let output_id = row_str(&existing, "output_id");
    if let Err(e) = principal.require_output_draft(&output_id) {
        return e.into_response();
    }
    if row_str(&existing, "status") == "sending" && !principal.is_admin() {
        return json_error(
            "issue_locked",
            "Cannot delete an issue while it is sending.",
            409,
        );
    }

    db.prepare("DELETE FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .run()
        .await?;
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn test_send(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let issue = db
        .prepare("SELECT * FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(issue) = issue else {
        return json_error("not_found", "Issue not found.", 404);
    };
    let output_id = row_str(&issue, "output_id");
    if let Err(e) = principal.require_output_draft(&output_id) {
        return e.into_response();
    }

    let payload = req
        .json::<TestSendBody>()
        .await
        .unwrap_or(TestSendBody { to: None });
    let to_raw = payload
        .to
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&principal.user.email);
    let Some(to) = normalize_email(to_raw) else {
        return json_error("invalid_email", "Invalid test recipient email.", 400);
    };

    let output = db
        .prepare("SELECT name, from_name, from_email, reply_to FROM outputs WHERE id = ?")
        .bind(&[output_id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Output not found"))?;

    let subject = format!("[TEST] {}", row_str(&issue, "subject"));
    let body_md = row_str(&issue, "body_markdown");
    let inner_html = row_opt_str(&issue, "body_html")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| markdown_to_html(&body_md));
    let list_name = row_str(&output, "name");
    let preview_url = format!(
        "{}/subscription/manage/preview",
        public_base_url(env, Some(&req))
    );
    let footer = EmailFooter {
        list_name: &list_name,
        unsubscribe_url: Some(&preview_url),
        manage_url: Some(&preview_url),
    };
    let brand = app_name(env);
    let logo = env_opt(env, "LOGO_URL");

    let outbound = OutboundEmail {
        from: format_from(
            &row_str(&output, "from_name"),
            &row_str(&output, "from_email"),
        )?,
        to: to.clone(),
        subject,
        text: Some(wrap_text(&body_md, &footer)),
        html: Some(wrap_html(
            &row_str(&issue, "subject"),
            &brand,
            logo.as_deref(),
            &inner_html,
            &footer,
        )),
        reply_to: row_opt_str(&output, "reply_to").filter(|s| !s.trim().is_empty()),
        headers: vec![("X-GossipGirl-Test".to_string(), "1".to_string())],
    };

    CloudflareEmailTransport::new(env).send(&outbound).await?;
    json_response(&serde_json::json!({ "ok": true, "to": to }), 200)
}

pub async fn publish(
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let issue = db
        .prepare("SELECT * FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(issue) = issue else {
        return json_error("not_found", "Issue not found.", 404);
    };
    let output_id = row_str(&issue, "output_id");
    if let Err(e) = principal.require_output_publish(&output_id) {
        return e.into_response();
    }
    let status = row_str(&issue, "status");
    if matches!(status.as_str(), "sending" | "sent") {
        return json_error(
            "already_published",
            "This issue is already sending or sent.",
            409,
        );
    }

    let queued = enqueue_issue_deliveries(env, db, id, &output_id).await?;
    let updated = db
        .prepare("SELECT * FROM issues WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Issue disappeared"))?;

    json_response(
        &serde_json::json!({
            "ok": true,
            "queued": queued,
            "issue": row_to_json(&updated),
        }),
        200,
    )
}

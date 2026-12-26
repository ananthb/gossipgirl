//! `SEND_QUEUE` fan-out consumer and `gossipgirl-send-dlq` terminal failure handler.

use worker::*;

use crate::crypto::{sign_token, signing_secret, TokenPurpose};
use crate::db::{js_i64, row_i64, row_opt_str, row_str};
use crate::email::render::{markdown_to_html, wrap_html, wrap_text, EmailFooter};
use crate::email::{format_from, CloudflareEmailTransport, EmailTransport, OutboundEmail};
use crate::helpers::{app_name, env_opt, generate_id, now_epoch_secs, now_iso, public_base_url};
use crate::types::SendDeliveryJob;

pub const PRIMARY_QUEUE_NAME: &str = "gossipgirl-send";
pub const DLQ_QUEUE_NAME: &str = "gossipgirl-send-dlq";
const UNSUB_TTL_SECS: i64 = 365 * 24 * 60 * 60;

/// Fan out an issue to all confirmed, enabled subscribers of `output_id`.
/// Creates `deliveries` rows and enqueues jobs onto `SEND_QUEUE`.
/// Returns the total recipient count queued.
pub async fn enqueue_issue_deliveries(
    env: &Env,
    db: &D1Database,
    issue_id: &str,
    output_id: &str,
) -> Result<i64> {
    let subscribers = db
        .prepare(
            "SELECT s.id, s.email \
             FROM subscribers s \
             JOIN subscriptions sub ON sub.subscriber_id = s.id \
             WHERE sub.output_id = ? AND sub.status = 'confirmed' AND s.status = 'enabled' \
             ORDER BY s.created_at ASC",
        )
        .bind(&[output_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let now = now_iso();
    if subscribers.is_empty() {
        db.prepare(
            "UPDATE issues SET status = 'sent', total_count = 0, sent_count = 0, failed_count = 0, sent_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&[now.clone().into(), now.into(), issue_id.into()])?
        .run()
        .await?;
        return Ok(0);
    }

    let total = subscribers.len() as i64;
    db.prepare(
        "UPDATE issues SET status = 'sending', total_count = ?, sent_count = 0, failed_count = 0, updated_at = ? WHERE id = ?",
    )
    .bind(&[js_i64(total), now.clone().into(), issue_id.into()])?
    .run()
    .await?;

    let queue = env.queue("SEND_QUEUE")?;
    for row in &subscribers {
        let sub_id = row_str(row, "id");
        let email = row_str(row, "email");
        let delivery_id = generate_id();

        db.prepare(
            "INSERT INTO deliveries (id, issue_id, subscriber_id, email, status, attempts, last_error, sent_at, created_at, updated_at) \
             VALUES (?, ?, ?, ?, 'queued', 0, NULL, NULL, ?, ?) \
             ON CONFLICT(issue_id, subscriber_id) DO NOTHING",
        )
        .bind(&[
            delivery_id.clone().into(),
            issue_id.into(),
            sub_id.clone().into(),
            email.clone().into(),
            now.clone().into(),
            now.clone().into(),
        ])?
        .run()
        .await?;

        let job = SendDeliveryJob {
            delivery_id,
            issue_id: issue_id.to_string(),
            output_id: output_id.to_string(),
            subscriber_id: sub_id,
            email,
        };
        queue.send(&job).await?;
    }

    Ok(total)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueKind {
    Primary,
    DeadLetter,
}

/// Map a queue name to its handler kind.
pub fn queue_kind(name: &str) -> Option<QueueKind> {
    match name {
        PRIMARY_QUEUE_NAME => Some(QueueKind::Primary),
        DLQ_QUEUE_NAME => Some(QueueKind::DeadLetter),
        _ => None,
    }
}

/// Process a batch from `gossipgirl-send` or `gossipgirl-send-dlq`.
pub async fn process_batch(batch: MessageBatch<()>, env: Env) -> Result<()> {
    let kind = queue_kind(&batch.queue())
        .ok_or_else(|| Error::from(format!("Unexpected queue: {}", batch.queue())))?;
    let db = env.d1("DB")?;

    for msg in batch.raw_iter() {
        let job: SendDeliveryJob = match serde_wasm_bindgen::from_value(msg.body()) {
            Ok(j) => j,
            Err(e) => {
                console_log!("queue: invalid message {}: {:?}", msg.id(), e);
                msg.ack();
                continue;
            }
        };

        let result = match kind {
            QueueKind::Primary => process_primary_job(&env, &db, &job).await,
            QueueKind::DeadLetter => process_dlq_job(&db, &job).await,
        };

        match result {
            Ok(()) => msg.ack(),
            Err(e) => {
                console_log!(
                    "queue: job delivery_id={} failed (kind={kind:?}): {e}",
                    job.delivery_id
                );
                if kind == QueueKind::Primary {
                    let _ = record_attempt_error(&db, &job.delivery_id, &e.to_string()).await;
                    msg.retry();
                } else {
                    msg.ack();
                }
            }
        }
    }

    Ok(())
}

async fn process_primary_job(env: &Env, db: &D1Database, job: &SendDeliveryJob) -> Result<()> {
    // Skip if already delivered (idempotent retry protection).
    let existing = db
        .prepare("SELECT status FROM deliveries WHERE id = ?")
        .bind(&[job.delivery_id.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;
    if let Some(row) = existing {
        if row_str(&row, "status") == "sent" {
            return Ok(());
        }
    }

    let issue = db
        .prepare("SELECT subject, body_markdown, body_html FROM issues WHERE id = ?")
        .bind(&[job.issue_id.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(issue) = issue else {
        return Ok(());
    };

    let output = db
        .prepare("SELECT name, from_name, from_email, reply_to FROM outputs WHERE id = ?")
        .bind(&[job.output_id.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(output) = output else {
        return Err(Error::from("Output not found for delivery job"));
    };

    let subject = row_str(&issue, "subject");
    let body_md = row_str(&issue, "body_markdown");
    let inner_html = row_opt_str(&issue, "body_html")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| markdown_to_html(&body_md));

    let list_name = row_str(&output, "name");
    let from_name = row_str(&output, "from_name");
    let from_email = row_str(&output, "from_email");
    let reply_to = row_opt_str(&output, "reply_to").filter(|s| !s.trim().is_empty());

    let secret = signing_secret(env).await?;
    let exp = now_epoch_secs() + UNSUB_TTL_SECS;
    let oid_vec = vec![job.output_id.clone()];
    let unsub_tok = sign_token(
        &secret,
        TokenPurpose::Unsub,
        &job.subscriber_id,
        &oid_vec,
        exp,
    )?;
    let manage_tok = sign_token(
        &secret,
        TokenPurpose::Manage,
        &job.subscriber_id,
        &oid_vec,
        exp,
    )?;

    let base = public_base_url(env, None);
    let unsub_url = format!("{base}/subscription/unsub/{unsub_tok}");
    let manage_url = format!("{base}/subscription/manage/{manage_tok}");

    let footer = EmailFooter {
        list_name: &list_name,
        unsubscribe_url: Some(&unsub_url),
        manage_url: Some(&manage_url),
    };
    let brand = app_name(env);
    let logo = env_opt(env, "LOGO_URL");
    let html = wrap_html(&subject, &brand, logo.as_deref(), &inner_html, &footer);
    let text = wrap_text(&body_md, &footer);

    let outbound = OutboundEmail {
        from: format_from(&from_name, &from_email)?,
        to: job.email.clone(),
        subject,
        text: Some(text),
        html: Some(html),
        reply_to,
        headers: vec![
            ("List-Unsubscribe".to_string(), format!("<{unsub_url}>")),
            (
                "List-Unsubscribe-Post".to_string(),
                "List-Unsubscribe=One-Click".to_string(),
            ),
            ("Precedence".to_string(), "bulk".to_string()),
            ("X-GossipGirl-Issue".to_string(), job.issue_id.clone()),
        ],
    };

    CloudflareEmailTransport::new(env).send(&outbound).await?;

    let now = now_iso();
    db.prepare(
        "UPDATE deliveries SET status = 'sent', attempts = attempts + 1, last_error = NULL, sent_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&[now.clone().into(), now.into(), job.delivery_id.clone().into()])?
    .run()
    .await?;

    recalculate_issue_counts(db, &job.issue_id).await?;
    Ok(())
}

async fn process_dlq_job(db: &D1Database, job: &SendDeliveryJob) -> Result<()> {
    let now = now_iso();
    db.prepare(
        "UPDATE deliveries SET status = 'failed', last_error = COALESCE(last_error, 'Dead-lettered after max retries'), updated_at = ? \
         WHERE id = ? AND status != 'sent'",
    )
    .bind(&[now.into(), job.delivery_id.clone().into()])?
    .run()
    .await?;

    recalculate_issue_counts(db, &job.issue_id).await?;
    Ok(())
}

async fn record_attempt_error(db: &D1Database, delivery_id: &str, err: &str) -> Result<()> {
    let now = now_iso();
    let truncated: String = err.chars().take(500).collect();
    db.prepare(
        "UPDATE deliveries SET attempts = attempts + 1, last_error = ?, updated_at = ? WHERE id = ? AND status != 'sent'",
    )
    .bind(&[truncated.into(), now.into(), delivery_id.into()])?
    .run()
    .await?;
    Ok(())
}

/// Recompute `sent_count` and `failed_count` on an issue and finalize its status
/// when every delivery reaches a terminal state.
pub async fn recalculate_issue_counts(db: &D1Database, issue_id: &str) -> Result<()> {
    let row = db
        .prepare(
            "SELECT \
               SUM(CASE WHEN status = 'sent' THEN 1 ELSE 0 END) AS sent_cnt, \
               SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END) AS failed_cnt, \
               COUNT(*) AS total_cnt \
             FROM deliveries WHERE issue_id = ?",
        )
        .bind(&[issue_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;

    let Some(row) = row else {
        return Ok(());
    };
    let sent_cnt = row_i64(&row, "sent_cnt");
    let failed_cnt = row_i64(&row, "failed_cnt");
    let total_cnt = row_i64(&row, "total_cnt");
    let now = now_iso();

    if total_cnt > 0 && sent_cnt + failed_cnt >= total_cnt {
        let final_status = if sent_cnt > 0 { "sent" } else { "failed" };
        db.prepare(
            "UPDATE issues SET status = ?, total_count = ?, sent_count = ?, failed_count = ?, sent_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&[
            final_status.into(),
            js_i64(total_cnt),
            js_i64(sent_cnt),
            js_i64(failed_cnt),
            now.clone().into(),
            now.into(),
            issue_id.into(),
        ])?
        .run()
        .await?;
    } else {
        db.prepare(
            "UPDATE issues SET total_count = ?, sent_count = ?, failed_count = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&[
            js_i64(total_cnt),
            js_i64(sent_cnt),
            js_i64(failed_cnt),
            now.into(),
            issue_id.into(),
        ])?
        .run()
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_kind_routes_primary_and_dlq_only() {
        assert_eq!(queue_kind("gossipgirl-send"), Some(QueueKind::Primary));
        assert_eq!(
            queue_kind("gossipgirl-send-dlq"),
            Some(QueueKind::DeadLetter)
        );
        assert_eq!(queue_kind("other-queue"), None);
    }
}

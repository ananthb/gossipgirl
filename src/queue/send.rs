//! `SEND_QUEUE` multi-channel fan-out consumer (`email`, `whatsapp`, `whatsapp_channel`)
//! and `gossipgirl-send-dlq` terminal failure handler.

use worker::*;

#[cfg(feature = "whatsapp")]
use crate::crypto::decrypt_secret;
use crate::crypto::{sign_token, signing_secret, TokenPurpose};
use crate::db::{js_i64, row_opt_str, row_str};
use crate::email::render::{
    markdown_to_html, wrap_html_branded, wrap_text, EmailBranding, EmailFooter,
};
use crate::email::{format_from, send_via_email_account, OutboundEmail};
use crate::helpers::{app_name, env_opt, now_epoch_secs, now_iso, public_base_url};
use crate::types::SendDeliveryJob;
#[cfg(feature = "whatsapp")]
use crate::whatsapp::{
    resolve_whatsapp_token, send_whatsapp_channel_broadcast, send_whatsapp_template,
    send_whatsapp_text,
};

pub const PRIMARY_QUEUE_NAME: &str = "gossipgirl-send";
pub const DLQ_QUEUE_NAME: &str = "gossipgirl-send-dlq";
const DELIVERY_LEASE_SECS: u32 = 60;
const UNSUB_TTL_SECS: i64 = 365 * 24 * 60 * 60;

// Direct multi-channel deliveries (email + 1:1 WhatsApp Cloud API) keyed by endpoint_id.
const PREPARE_DIRECT_DELIVERIES: &str = "
    INSERT INTO deliveries (
        id, org_id, issue_id, output_id, account_id, channel, subscriber_id, endpoint_id,
        email, address, status, created_at, updated_at
    )
    SELECT
        lower(hex(randomblob(16))),
        i.org_id,
        i.id,
        COALESCE(MAX(CASE WHEN es.output_id = i.output_id THEN es.output_id END), MIN(es.output_id)),
        COALESCE(MAX(CASE WHEN es.output_id = i.output_id THEN oa.account_id END), MIN(oa.account_id)),
        ep.channel,
        ep.subscriber_id,
        ep.id,
        CASE WHEN ep.channel = 'email' THEN ep.address ELSE '' END,
        ep.address,
        'queued',
        ?3,
        ?3
    FROM issues i
    JOIN issue_outputs target ON target.issue_id = i.id
    JOIN output_accounts oa ON oa.output_id = target.output_id
    JOIN accounts a ON a.id = oa.account_id AND a.enabled = 1 AND a.delivery_mode = 'direct'
    JOIN endpoint_subscriptions es ON es.output_id = target.output_id AND es.status = 'confirmed'
    JOIN subscriber_endpoints ep ON ep.id = es.endpoint_id AND ep.channel = a.channel AND ep.status = 'active'
    JOIN subscribers s ON s.id = ep.subscriber_id AND s.status = 'enabled'
    WHERE i.id = ?1 AND i.updated_at = ?2 AND i.status IN ('draft', 'scheduled', 'failed')
    GROUP BY ep.id
    ON CONFLICT(issue_id, endpoint_id) WHERE endpoint_id IS NOT NULL DO UPDATE SET
        output_id = excluded.output_id,
        account_id = excluded.account_id,
        address = excluded.address,
        email = excluded.email,
        status = 'queued',
        last_error = NULL,
        lease_until = NULL,
        updated_at = excluded.updated_at
    WHERE deliveries.status = 'failed'
    RETURNING id, output_id, account_id, channel, subscriber_id, endpoint_id, email, address";

// Broadcast deliveries (e.g. WhatsApp Channels) keyed by (issue_id, account_id).
const PREPARE_BROADCAST_DELIVERIES: &str = "
    INSERT INTO deliveries (
        id, org_id, issue_id, output_id, account_id, channel, subscriber_id, endpoint_id,
        email, address, status, created_at, updated_at
    )
    SELECT
        lower(hex(randomblob(16))),
        i.org_id,
        i.id,
        COALESCE(MAX(CASE WHEN oa.output_id = i.output_id THEN oa.output_id END), MIN(oa.output_id)),
        a.id,
        a.channel,
        NULL,
        NULL,
        '',
        COALESCE(a.external_id, a.display_address),
        'queued',
        ?3,
        ?3
    FROM issues i
    JOIN issue_outputs target ON target.issue_id = i.id
    JOIN output_accounts oa ON oa.output_id = target.output_id
    JOIN accounts a ON a.id = oa.account_id AND a.enabled = 1 AND a.delivery_mode = 'broadcast'
    WHERE i.id = ?1 AND i.updated_at = ?2 AND i.status IN ('draft', 'scheduled', 'failed')
    GROUP BY a.id
    ON CONFLICT(issue_id, account_id) WHERE endpoint_id IS NULL AND account_id IS NOT NULL DO UPDATE SET
        output_id = excluded.output_id,
        address = excluded.address,
        status = 'queued',
        last_error = NULL,
        lease_until = NULL,
        updated_at = excluded.updated_at
    WHERE deliveries.status = 'failed'
    RETURNING id, output_id, account_id, channel, subscriber_id, endpoint_id, email, address";

/// Claim the authorized campaign revision and prepare its multi-channel recipients atomically.
pub async fn enqueue_issue_deliveries(
    env: &Env,
    db: &D1Database,
    issue_id: &str,
    updated_at: &str,
) -> Result<Option<i64>> {
    let queue = env.queue("SEND_QUEUE")?;
    let now = now_iso();
    let params = [issue_id.into(), updated_at.into(), now.into()];
    let results = db
        .batch(vec![
            db.prepare(PREPARE_DIRECT_DELIVERIES).bind(&params)?,
            db.prepare(PREPARE_BROADCAST_DELIVERIES).bind(&params)?,
            db.prepare(
                "UPDATE issues SET status = 'sending', updated_at = ?3, sent_at = NULL
                 WHERE id = ?1 AND updated_at = ?2 AND status IN ('draft', 'scheduled', 'failed')
                 RETURNING id",
            )
            .bind(&params)?,
        ])
        .await?;
    if results[2].results::<serde_json::Value>()?.is_empty() {
        return Ok(None);
    }

    let mut rows = results[0].results::<serde_json::Value>()?;
    rows.extend(results[1].results::<serde_json::Value>()?);
    recalculate_issue_counts(db, issue_id).await?;

    let jobs: Vec<_> = rows
        .iter()
        .map(|row| SendDeliveryJob {
            delivery_id: row_str(row, "id"),
            issue_id: issue_id.to_owned(),
            output_id: row_str(row, "output_id"),
            account_id: row_opt_str(row, "account_id"),
            channel: row_opt_str(row, "channel").unwrap_or_else(|| "email".to_string()),
            subscriber_id: row_opt_str(row, "subscriber_id").unwrap_or_default(),
            endpoint_id: row_opt_str(row, "endpoint_id"),
            email: row_opt_str(row, "email").unwrap_or_default(),
            address: row_opt_str(row, "address").unwrap_or_default(),
        })
        .collect();

    for (index, batch) in jobs.chunks(100).enumerate() {
        if let Err(error) = queue.send_batch(batch.to_vec()).await {
            let remaining: Vec<_> = jobs[index * 100..]
                .iter()
                .map(|job| &job.delivery_id)
                .collect();
            db.prepare(
                "UPDATE deliveries SET status = 'failed', last_error = 'Queue submission failed', updated_at = ?
                 WHERE issue_id = ? AND status = 'queued' AND id IN (SELECT value FROM json_each(?))",
            )
            .bind(&[
                now_iso().into(),
                issue_id.into(),
                serde_json::to_string(&remaining)?.into(),
            ])?
            .run()
            .await?;
            recalculate_issue_counts(db, issue_id).await?;
            return Err(error);
        }
    }
    Ok(Some(jobs.len() as i64))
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
            QueueKind::DeadLetter => process_dlq_job(&db, &job).await.map(|_| true),
        };

        match result {
            Ok(true) => msg.ack(),
            Ok(false) => msg.retry_with_options(
                &QueueRetryOptionsBuilder::new()
                    .with_delay_seconds(DELIVERY_LEASE_SECS)
                    .build(),
            ),
            Err(e) => {
                console_log!(
                    "queue: job delivery_id={} channel={} failed (kind={kind:?}): {e}",
                    job.delivery_id,
                    job.channel
                );
                if kind == QueueKind::Primary {
                    msg.retry();
                } else {
                    msg.ack();
                }
            }
        }
    }

    Ok(())
}

/// Claim a delivery lease and dispatch via Email, WhatsApp Cloud API, or WhatsApp Channel.
async fn process_primary_job(env: &Env, db: &D1Database, job: &SendDeliveryJob) -> Result<bool> {
    let delivery = db
        .prepare(
            "SELECT d.org_id, d.status, d.channel, d.output_id, d.account_id, d.subscriber_id, d.endpoint_id,
                    d.email, d.address,
                    i.subject, i.body_markdown, i.body_html,
                    v.subject AS var_subject, v.body_markdown AS var_md, v.body_html AS var_html,
                    v.body_text AS var_text, v.template_name, v.template_lang,
                    v.template_params_json, v.button_url_param, v.media_urls_json AS var_media_urls,
                    o.name AS list_name, o.from_name, o.from_email, o.reply_to, o.branding_json,
                    a.provider AS acct_provider, a.external_id AS acct_external_id, a.display_address AS acct_display,
                    a.config_json AS acct_config, a.secret_encrypted AS acct_secret,
                    a.delivery_mode AS acct_mode, a.enabled AS acct_enabled,
                    ep.status AS ep_status, s.status AS sub_status, es.status AS es_status
             FROM deliveries d
             JOIN issues i ON i.id = d.issue_id
             LEFT JOIN issue_variants v ON v.issue_id = d.issue_id AND v.channel = d.channel
             LEFT JOIN outputs o ON o.id = COALESCE(d.output_id, i.output_id)
             LEFT JOIN accounts a ON a.id = d.account_id
             LEFT JOIN subscriber_endpoints ep ON ep.id = d.endpoint_id
             LEFT JOIN subscribers s ON s.id = d.subscriber_id
             LEFT JOIN endpoint_subscriptions es
                 ON es.endpoint_id = d.endpoint_id AND es.output_id = COALESCE(d.output_id, i.output_id)
             WHERE d.id = ? AND d.issue_id = ?",
        )
        .bind(&[job.delivery_id.as_str().into(), job.issue_id.as_str().into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(delivery) = delivery else {
        return recalculate_issue_counts(db, &job.issue_id)
            .await
            .map(|_| true);
    };
    if row_str(&delivery, "status") != "queued" {
        return recalculate_issue_counts(db, &job.issue_id)
            .await
            .map(|_| true);
    }

    let channel = row_opt_str(&delivery, "channel").unwrap_or_else(|| "email".to_string());
    let is_broadcast = matches!(channel.as_str(), "whatsapp_channel" | "instagram");

    if !is_broadcast {
        let still_active = row_opt_str(&delivery, "sub_status").as_deref() == Some("enabled")
            && row_opt_str(&delivery, "ep_status").as_deref() == Some("active")
            && row_opt_str(&delivery, "es_status").as_deref() == Some("confirmed");
        if !still_active {
            db.prepare(
                "UPDATE deliveries SET status = 'failed', last_error = 'Subscription no longer active', updated_at = ?
                 WHERE id = ? AND status = 'queued'",
            )
            .bind(&[now_iso().into(), job.delivery_id.as_str().into()])?
            .run()
            .await?;
            return recalculate_issue_counts(db, &job.issue_id)
                .await
                .map(|_| true);
        }
    }

    // Acquire a 60s lease before dispatching.
    let now = now_epoch_secs();
    let lease = now + i64::from(DELIVERY_LEASE_SECS);
    let claimed = db
        .prepare(
            "UPDATE deliveries SET lease_until = ?1, attempts = attempts + 1
             WHERE id = ?2 AND status = 'queued' AND (lease_until IS NULL OR lease_until <= ?3)
             RETURNING id",
        )
        .bind(&[js_i64(lease), job.delivery_id.as_str().into(), js_i64(now)])?
        .first::<serde_json::Value>(None)
        .await?;
    if claimed.is_none() {
        return Ok(false);
    }

    let dispatch_result: Result<Option<String>> = match channel.as_str() {
        "email" => dispatch_email(env, job, &delivery).await.map(|_| None),
        #[cfg(feature = "whatsapp")]
        "whatsapp" => dispatch_whatsapp(env, &delivery).await,
        #[cfg(feature = "whatsapp")]
        "whatsapp_channel" => dispatch_whatsapp_channel(env, &delivery).await,
        #[cfg(not(feature = "whatsapp"))]
        "whatsapp" | "whatsapp_channel" => Err(Error::from(
            "WhatsApp delivery is disabled in this build (enable cargo feature 'whatsapp')",
        )),
        "instagram" => dispatch_instagram(env, &delivery).await,
        other => Err(Error::from(format!("Unsupported channel: {other}"))),
    };

    match dispatch_result {
        Err(error) => {
            let truncated: String = error.to_string().chars().take(500).collect();
            db.prepare(
                "UPDATE deliveries SET lease_until = NULL, last_error = ?, updated_at = ?
                 WHERE id = ? AND lease_until = ? AND status = 'queued'",
            )
            .bind(&[
                truncated.into(),
                now_iso().into(),
                job.delivery_id.as_str().into(),
                js_i64(lease),
            ])?
            .run()
            .await?;
            Err(error)
        }
        Ok(provider_msg_id) => {
            let now = now_iso();
            let msg_id_js = match provider_msg_id {
                Some(id) => id.into(),
                None => wasm_bindgen::JsValue::NULL,
            };
            db.prepare(
                "UPDATE deliveries
                 SET status = 'sent', lease_until = NULL, last_error = NULL,
                     provider_message_id = COALESCE(?, provider_message_id),
                     sent_at = ?, updated_at = ?
                 WHERE id = ? AND status = 'queued'",
            )
            .bind(&[
                msg_id_js,
                now.clone().into(),
                now.into(),
                job.delivery_id.clone().into(),
            ])?
            .run()
            .await?;
            let _ = crate::api::billing::charge_delivery_credit(
                env,
                db,
                &row_str(&delivery, "org_id"),
                &job.delivery_id,
            )
            .await;
            recalculate_issue_counts(db, &job.issue_id).await?;
            Ok(true)
        }
    }
}

async fn dispatch_email(
    env: &Env,
    job: &SendDeliveryJob,
    delivery: &serde_json::Value,
) -> Result<()> {
    let subject = row_opt_str(delivery, "var_subject")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| row_str(delivery, "subject"));
    let body_md = row_opt_str(delivery, "var_md")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| row_str(delivery, "body_markdown"));
    let inner_html = row_opt_str(delivery, "var_html")
        .or_else(|| row_opt_str(delivery, "body_html"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| markdown_to_html(&body_md));

    let acct_cfg: serde_json::Value = row_opt_str(delivery, "acct_config")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let list_name = row_str(delivery, "list_name");
    let from_name = acct_cfg
        .get("fromName")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| row_str(delivery, "from_name"));
    let from_email = acct_cfg
        .get("fromEmail")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| row_str(delivery, "from_email"));
    let reply_to = acct_cfg
        .get("replyTo")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| row_opt_str(delivery, "reply_to").filter(|s| !s.trim().is_empty()));

    let secret = signing_secret(env).await?;
    let exp = now_epoch_secs() + UNSUB_TTL_SECS;
    let oid_vec = vec![job.output_id.clone()];
    let sub_id =
        row_opt_str(delivery, "subscriber_id").unwrap_or_else(|| job.subscriber_id.clone());
    let unsub_tok = sign_token(&secret, TokenPurpose::Unsub, &sub_id, &oid_vec, exp)?;
    let manage_tok = sign_token(&secret, TokenPurpose::Manage, &sub_id, &oid_vec, exp)?;

    let base = public_base_url(env, None);
    let unsub_url = format!("{base}/subscription/unsub/{unsub_tok}");
    let manage_url = format!("{base}/subscription/manage/{manage_tok}");

    let footer = EmailFooter {
        list_name: &list_name,
        unsubscribe_url: Some(&unsub_url),
        manage_url: Some(&manage_url),
    };
    let fallback_brand = if from_name.trim().is_empty() {
        app_name(env)
    } else {
        from_name.clone()
    };
    let logo = env_opt(env, "LOGO_URL");
    let branding = EmailBranding::from_json(
        row_opt_str(delivery, "branding_json").as_deref(),
        &fallback_brand,
        logo.as_deref(),
    );
    let html = wrap_html_branded(&subject, &branding, &inner_html, &footer);
    let text = wrap_text(&body_md, &footer);

    let to_addr = row_opt_str(delivery, "address")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| row_str(delivery, "email"));
    let outbound = OutboundEmail {
        from: format_from(&from_name, &from_email)?,
        to: to_addr,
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
    send_via_email_account(
        env,
        row_opt_str(delivery, "acct_provider").as_deref(),
        &acct_cfg,
        row_opt_str(delivery, "acct_secret").as_deref(),
        &outbound,
    )
    .await
}

#[cfg(feature = "whatsapp")]
async fn dispatch_whatsapp(env: &Env, delivery: &serde_json::Value) -> Result<Option<String>> {
    let phone_number_id = row_opt_str(delivery, "acct_external_id")
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Error::from("WhatsApp account missing phone_number_id"))?;
    let token =
        resolve_whatsapp_token(env, row_opt_str(delivery, "acct_secret").as_deref()).await?;
    let to = row_str(delivery, "address");
    let acct_cfg: serde_json::Value = row_opt_str(delivery, "acct_config")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));

    let template_name = row_opt_str(delivery, "template_name")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            acct_cfg
                .get("templateName")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
        });

    if let Some(tpl) = template_name {
        let lang = row_opt_str(delivery, "template_lang")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                acct_cfg
                    .get("templateLang")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "en".to_string());
        let mut params: Vec<String> = row_opt_str(delivery, "template_params_json")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if params.is_empty() {
            let subject = row_str(delivery, "subject");
            let text = row_opt_str(delivery, "var_text")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| row_str(delivery, "body_markdown"));
            params.push(subject);
            params.push(text.chars().take(900).collect());
        }
        let btn = row_opt_str(delivery, "button_url_param");
        send_whatsapp_template(
            &token,
            &phone_number_id,
            &to,
            &tpl,
            &lang,
            &params,
            btn.as_deref(),
        )
        .await
        .map_err(|e| e.into_error())
    } else {
        let text = row_opt_str(delivery, "var_text")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                let subj = row_str(delivery, "subject");
                let body = row_str(delivery, "body_markdown");
                format!("*{subj}*\n\n{body}")
            });
        send_whatsapp_text(&token, &phone_number_id, &to, &text)
            .await
            .map_err(|e| e.into_error())
    }
}

#[cfg(feature = "whatsapp")]
async fn dispatch_whatsapp_channel(
    env: &Env,
    delivery: &serde_json::Value,
) -> Result<Option<String>> {
    let channel_id = row_opt_str(delivery, "acct_external_id")
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Error::from("WhatsApp Channel account missing external_id"))?;
    let acct_cfg: serde_json::Value = row_opt_str(delivery, "acct_config")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let api_base = acct_cfg
        .get("apiBase")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let token = match row_opt_str(delivery, "acct_secret").filter(|s| !s.is_empty()) {
        Some(enc) => decrypt_secret(env, &enc).await.ok(),
        None => None,
    };
    let text = row_opt_str(delivery, "var_text")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            let subj = row_str(delivery, "subject");
            let body = row_str(delivery, "body_markdown");
            format!("*{subj}*\n\n{body}")
        });
    send_whatsapp_channel_broadcast(api_base, token.as_deref(), &channel_id, &text)
        .await
        .map_err(|e| e.into_error())
}

async fn dispatch_instagram(env: &Env, delivery: &serde_json::Value) -> Result<Option<String>> {
    let ig_user_id = row_opt_str(delivery, "acct_external_id")
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Error::from("Instagram account missing igUserId (external_id)"))?;
    let enc = row_opt_str(delivery, "acct_secret")
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Error::from("Instagram account has no access token stored"))?;
    let token = crate::crypto::decrypt_secret(env, &enc).await?;

    let caption = row_opt_str(delivery, "var_text")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            let subj = row_str(delivery, "subject");
            let body = row_str(delivery, "body_markdown");
            if subj.trim().is_empty() {
                body
            } else {
                format!("{subj}\n\n{body}")
            }
        });
    let mut media_urls: Vec<String> = row_opt_str(delivery, "var_media_urls")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if media_urls.is_empty() {
        media_urls =
            crate::instagram::extract_markdown_image_urls(&row_str(delivery, "body_markdown"));
    }
    crate::instagram::publish_instagram_post(&ig_user_id, &token, &caption, &media_urls).await
}

async fn process_dlq_job(db: &D1Database, job: &SendDeliveryJob) -> Result<()> {
    let now = now_iso();
    db.prepare(
        "UPDATE deliveries SET status = 'failed', last_error = COALESCE(last_error, 'Dead-lettered after max retries'), updated_at = ? \
         WHERE id = ? AND status = 'queued'",
    )
    .bind(&[now.into(), job.delivery_id.clone().into()])?
    .run()
    .await?;

    recalculate_issue_counts(db, &job.issue_id).await?;
    Ok(())
}

/// Recompute `sent_count` and `failed_count` on an issue and finalize its status
/// when every delivery reaches a terminal state.
pub async fn recalculate_issue_counts(db: &D1Database, issue_id: &str) -> Result<()> {
    db.prepare(
        "WITH counts AS (
            SELECT count(*) AS total,
                   count(*) FILTER (WHERE status IN ('sent', 'delivered', 'read')) AS sent,
                   count(*) FILTER (WHERE status = 'failed') AS failed
            FROM deliveries WHERE issue_id = ?1
         )
         UPDATE issues SET
            total_count = counts.total, sent_count = counts.sent, failed_count = counts.failed,
            status = CASE WHEN counts.sent + counts.failed < counts.total THEN 'sending'
                          WHEN counts.failed > 0 THEN 'failed' ELSE 'sent' END,
            sent_at = CASE WHEN counts.sent = counts.total THEN ?2 ELSE NULL END,
            updated_at = ?2
         FROM counts WHERE issues.id = ?1 AND issues.status IN ('sending', 'sent', 'failed')",
    )
    .bind(&[issue_id.into(), now_iso().into()])?
    .run()
    .await?;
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

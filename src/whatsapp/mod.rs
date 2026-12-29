//! Meta WhatsApp Cloud API (`v21.0`) client, webhook handler, and Embedded Signup.
//! Modeled after replybots' Cloudflare Worker integration, with AES-256-GCM encrypted
//! per-account tokens via GossipGirl's `ENCRYPTION_KEY`.

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::crypto::{decrypt_secret, encrypt_secret, verify_meta_signature};
use crate::db::row_opt_str;
use crate::helpers::{
    env_opt, generate_id, generate_token, json_error, json_response, normalize_phone,
    now_epoch_secs, now_iso, public_base_url, secret_async,
};

pub const META_API_VERSION: &str = "v21.0";
const SIGNUP_STATE_TTL_SECS: i64 = 600;

#[derive(Debug)]
#[allow(dead_code)]
pub enum WhatsAppSendError {
    NotSent(Error),
    Rejected { status: u16, error: Error },
    DeliveryUnknown(Error),
}

#[allow(dead_code)]
impl WhatsAppSendError {
    pub fn into_error(self) -> Error {
        match self {
            Self::NotSent(e) | Self::Rejected { error: e, .. } | Self::DeliveryUnknown(e) => e,
        }
    }

    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Rejected { status, .. } => *status == 429,
            Self::NotSent(_) => true,
            Self::DeliveryUnknown(_) => false,
        }
    }
}

fn classify_dispatch_error(status: u16, error: Error) -> WhatsAppSendError {
    if (400..500).contains(&status) && status != 408 {
        WhatsAppSendError::Rejected { status, error }
    } else {
        WhatsAppSendError::DeliveryUnknown(error)
    }
}

/// Resolve the Meta Graph API access token: prefer the account's encrypted token,
/// falling back to the platform-level `WHATSAPP_ACCESS_TOKEN` secret.
pub async fn resolve_whatsapp_token(env: &Env, secret_encrypted: Option<&str>) -> Result<String> {
    if let Some(enc) = secret_encrypted.filter(|s| !s.trim().is_empty()) {
        if let Ok(tok) = decrypt_secret(env, enc).await {
            if !tok.trim().is_empty() {
                return Ok(tok);
            }
        }
    }
    if let Some(tok) = secret_async(env, "WHATSAPP_ACCESS_TOKEN").await {
        return Ok(tok);
    }
    Err(Error::from(
        "No WhatsApp access token configured for this account or WHATSAPP_ACCESS_TOKEN",
    ))
}

/// Strip leading `+` for Meta Graph API `to` field (expects country code + digits).
pub fn wa_recipient_digits(phone: &str) -> String {
    phone.trim().trim_start_matches('+').to_string()
}

/// Build a WhatsApp Cloud API template message payload.
pub fn build_template_payload(
    to: &str,
    template_name: &str,
    lang_code: &str,
    body_params: &[String],
    button_url_param: Option<&str>,
) -> serde_json::Value {
    let mut components = Vec::new();
    if !body_params.is_empty() {
        let params: Vec<serde_json::Value> = body_params
            .iter()
            .map(|p| serde_json::json!({ "type": "text", "text": p }))
            .collect();
        components.push(serde_json::json!({
            "type": "body",
            "parameters": params,
        }));
    }
    if let Some(param) = button_url_param.map(str::trim).filter(|s| !s.is_empty()) {
        components.push(serde_json::json!({
            "type": "button",
            "sub_type": "url",
            "index": "0",
            "parameters": [{ "type": "text", "text": param }],
        }));
    }
    serde_json::json!({
        "messaging_product": "whatsapp",
        "to": wa_recipient_digits(to),
        "type": "template",
        "template": {
            "name": template_name,
            "language": { "code": lang_code },
            "components": components,
        }
    })
}

/// Send a plain text WhatsApp message via Meta Cloud API. Returns Meta's `wamid` if present.
pub async fn send_whatsapp_text(
    access_token: &str,
    phone_number_id: &str,
    to: &str,
    text: &str,
) -> std::result::Result<Option<String>, WhatsAppSendError> {
    let payload = serde_json::json!({
        "messaging_product": "whatsapp",
        "to": wa_recipient_digits(to),
        "type": "text",
        "text": { "body": text, "preview_url": true }
    });
    post_whatsapp_messages(access_token, phone_number_id, &payload).await
}

/// Send an approved WhatsApp template message via Meta Cloud API. Returns Meta's `wamid` if present.
pub async fn send_whatsapp_template(
    access_token: &str,
    phone_number_id: &str,
    to: &str,
    template_name: &str,
    lang_code: &str,
    body_params: &[String],
    button_url_param: Option<&str>,
) -> std::result::Result<Option<String>, WhatsAppSendError> {
    let payload =
        build_template_payload(to, template_name, lang_code, body_params, button_url_param);
    post_whatsapp_messages(access_token, phone_number_id, &payload).await
}

async fn post_whatsapp_messages(
    access_token: &str,
    phone_number_id: &str,
    payload: &serde_json::Value,
) -> std::result::Result<Option<String>, WhatsAppSendError> {
    let url = format!("https://graph.facebook.com/{META_API_VERSION}/{phone_number_id}/messages");
    let headers = Headers::new();
    headers
        .set("Authorization", &format!("Bearer {access_token}"))
        .map_err(WhatsAppSendError::NotSent)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(WhatsAppSendError::NotSent)?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(wasm_bindgen::JsValue::from_str(&payload.to_string())));
    let req = Request::new_with_init(&url, &init).map_err(WhatsAppSendError::NotSent)?;
    let mut resp = Fetch::Request(req)
        .send()
        .await
        .map_err(WhatsAppSendError::DeliveryUnknown)?;
    let status = resp.status_code();
    let body_text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        let preview: String = body_text.chars().take(300).collect();
        return Err(classify_dispatch_error(
            status,
            Error::from(format!("WhatsApp API HTTP {status}: {preview}")),
        ));
    }
    let msg_id = serde_json::from_str::<serde_json::Value>(&body_text)
        .ok()
        .and_then(|v| {
            v.get("messages")
                .and_then(|m| m.as_array())
                .and_then(|arr| arr.first())
                .and_then(|m| m.get("id"))
                .and_then(|id| id.as_str())
                .map(str::to_string)
        });
    Ok(msg_id)
}

/// Send a broadcast update to a WhatsApp Channel via a configured HTTP gateway
/// (`config.apiBase`, e.g. WAHA/bridge endpoint) or Graph API endpoint.
pub async fn send_whatsapp_channel_broadcast(
    api_base: &str,
    access_token: Option<&str>,
    channel_id: &str,
    text: &str,
) -> std::result::Result<Option<String>, WhatsAppSendError> {
    let base = api_base.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(WhatsAppSendError::Rejected {
            status: 400,
            error: Error::from("WhatsApp Channel account has no API endpoint (apiBase) configured"),
        });
    }
    let url = format!("{base}/channels/{channel_id}/messages");
    let headers = Headers::new();
    headers
        .set("Content-Type", "application/json")
        .map_err(WhatsAppSendError::NotSent)?;
    if let Some(tok) = access_token.filter(|s| !s.trim().is_empty()) {
        headers
            .set("Authorization", &format!("Bearer {tok}"))
            .map_err(WhatsAppSendError::NotSent)?;
    }
    let payload = serde_json::json!({
        "channelId": channel_id,
        "text": text,
    });
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(wasm_bindgen::JsValue::from_str(&payload.to_string())));
    let req = Request::new_with_init(&url, &init).map_err(WhatsAppSendError::NotSent)?;
    let mut resp = Fetch::Request(req)
        .send()
        .await
        .map_err(WhatsAppSendError::DeliveryUnknown)?;
    let status = resp.status_code();
    let body_text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        let preview: String = body_text.chars().take(300).collect();
        return Err(classify_dispatch_error(
            status,
            Error::from(format!("WhatsApp Channel HTTP {status}: {preview}")),
        ));
    }
    let msg_id = serde_json::from_str::<serde_json::Value>(&body_text)
        .ok()
        .and_then(|v| v.get("id").and_then(|x| x.as_str()).map(str::to_string));
    Ok(msg_id)
}

// ---------------------------------------------------------------------------
// Webhook parsing & handling (`GET`/`POST /webhook/whatsapp`)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhatsAppWebhookEvent {
    Status {
        message_id: String,
        status: String,
        error: Option<String>,
    },
    InboundText {
        message_id: String,
        phone_number_id: String,
        from: String,
        text: String,
        media_id: Option<String>,
    },
}

#[derive(Deserialize)]
struct WebhookPayload {
    object: Option<String>,
    #[serde(default)]
    entry: Vec<WebhookEntry>,
}

#[derive(Deserialize)]
struct WebhookEntry {
    #[serde(default)]
    changes: Vec<WebhookChange>,
}

#[derive(Deserialize)]
struct WebhookChange {
    #[serde(default)]
    field: String,
    value: Option<WebhookValue>,
}

#[derive(Deserialize)]
struct WebhookValue {
    metadata: Option<WebhookMetadata>,
    #[serde(default)]
    statuses: Vec<WebhookStatus>,
    #[serde(default)]
    messages: Vec<WebhookMessage>,
}

#[derive(Deserialize)]
struct WebhookMetadata {
    #[serde(default)]
    phone_number_id: String,
}

#[derive(Deserialize)]
struct WebhookStatus {
    id: String,
    status: String,
    #[serde(default)]
    errors: Vec<WebhookErrorItem>,
}

#[derive(Deserialize)]
struct WebhookErrorItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct WebhookMessage {
    #[serde(default)]
    id: String,
    from: String,
    text: Option<WebhookTextBody>,
    image: Option<WebhookMediaBody>,
}

#[derive(Deserialize)]
struct WebhookTextBody {
    body: String,
}

#[derive(Deserialize)]
struct WebhookMediaBody {
    id: String,
    #[serde(default)]
    caption: Option<String>,
}

/// Parse Meta WhatsApp Cloud API webhook payload into delivery status & inbound text events.
pub fn parse_webhook(body: &[u8]) -> std::result::Result<Vec<WhatsAppWebhookEvent>, String> {
    let payload: WebhookPayload =
        serde_json::from_slice(body).map_err(|e| format!("Invalid webhook JSON: {e}"))?;
    if payload.object.as_deref() != Some("whatsapp_business_account") {
        return Ok(Vec::new());
    }
    let mut events = Vec::new();
    for entry in payload.entry {
        for change in entry.changes {
            if change.field != "messages" {
                continue;
            }
            let Some(val) = change.value else { continue };
            let phone_number_id = val.metadata.map(|m| m.phone_number_id).unwrap_or_default();
            for st in val.statuses {
                let mapped = match st.status.as_str() {
                    "sent" | "delivered" | "read" | "failed" => st.status,
                    _ => continue,
                };
                let error = st.errors.first().map(|e| {
                    if !e.message.is_empty() {
                        e.message.clone()
                    } else {
                        e.title.clone()
                    }
                });
                events.push(WhatsAppWebhookEvent::Status {
                    message_id: st.id,
                    status: mapped,
                    error,
                });
            }
            for msg in val.messages {
                if let Some(text) = msg.text {
                    events.push(WhatsAppWebhookEvent::InboundText {
                        message_id: msg.id,
                        phone_number_id: phone_number_id.clone(),
                        from: msg.from,
                        text: text.body,
                        media_id: None,
                    });
                } else if let Some(image) = msg.image {
                    events.push(WhatsAppWebhookEvent::InboundText {
                        message_id: msg.id,
                        phone_number_id: phone_number_id.clone(),
                        from: msg.from,
                        text: image.caption.unwrap_or_default(),
                        media_id: Some(image.id),
                    });
                }
            }
        }
    }
    Ok(events)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboundCommand {
    OptOut,
    OptIn,
    None,
}

/// Classify standard WhatsApp opt-out / opt-in keywords.
pub fn classify_inbound_command(text: &str) -> InboundCommand {
    let norm = text.trim().to_ascii_uppercase();
    match norm.as_str() {
        "STOP" | "UNSUBSCRIBE" | "CANCEL" | "END" | "QUIT" | "OPTOUT" | "OPT OUT" => {
            InboundCommand::OptOut
        }
        "START" | "SUBSCRIBE" | "YES" | "OPTIN" | "OPT IN" | "UNSTOP" => InboundCommand::OptIn,
        _ => InboundCommand::None,
    }
}

/// Handle `GET` (verification challenge) and `POST` (status + opt-out) on `/webhook/whatsapp`.
pub async fn handle_webhook(mut req: Request, env: Env) -> Result<Response> {
    if req.method() == Method::Get {
        let url = req.url()?;
        let mut mode = None;
        let mut token = None;
        let mut challenge = None;
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "hub.mode" => mode = Some(v.into_owned()),
                "hub.verify_token" => token = Some(v.into_owned()),
                "hub.challenge" => challenge = Some(v.into_owned()),
                _ => {}
            }
        }
        let expected = secret_async(&env, "WHATSAPP_VERIFY_TOKEN")
            .await
            .or_else(|| env_opt(&env, "WHATSAPP_VERIFY_TOKEN"))
            .unwrap_or_default();
        if mode.as_deref() == Some("subscribe")
            && !expected.is_empty()
            && token.as_deref() == Some(expected.as_str())
        {
            return Response::ok(challenge.unwrap_or_default());
        }
        return json_error("forbidden", "Webhook verification failed.", 403);
    }

    if req.method() != Method::Post {
        return json_error("method_not_allowed", "Method not allowed.", 405);
    }

    let app_secret = secret_async(&env, "META_APP_SECRET")
        .await
        .unwrap_or_default();
    let sig_header = req
        .headers()
        .get("X-Hub-Signature-256")?
        .unwrap_or_default();
    let body = req.bytes().await?;
    if !verify_meta_signature(&app_secret, &sig_header, &body) {
        return json_error("invalid_signature", "Invalid webhook signature.", 401);
    }

    let events = match parse_webhook(&body) {
        Ok(e) => e,
        Err(msg) => return json_error("invalid_body", &msg, 400),
    };

    let db = env.d1("DB")?;
    let now = now_iso();
    for event in events {
        match event {
            WhatsAppWebhookEvent::Status {
                message_id,
                status,
                error,
            } => {
                // Only advance status forward (don't downgrade 'read' to 'delivered').
                let err_val = error.unwrap_or_default();
                let updated = db
                    .prepare(
                        "UPDATE deliveries
                         SET status = ?1,
                             last_error = CASE WHEN ?1 = 'failed' AND ?2 != '' THEN ?2 ELSE last_error END,
                             updated_at = ?3
                         WHERE provider_message_id = ?4
                           AND (
                             ?1 = 'failed'
                             OR (status IN ('queued', 'sent') AND ?1 IN ('sent', 'delivered', 'read'))
                             OR (status = 'delivered' AND ?1 = 'read')
                           )
                         RETURNING issue_id",
                    )
                    .bind(&[
                        status.into(),
                        err_val.into(),
                        now.clone().into(),
                        message_id.into(),
                    ])?
                    .first::<serde_json::Value>(None)
                    .await?;
                if let Some(row) = updated {
                    if let Some(issue_id) = row_opt_str(&row, "issue_id") {
                        let _ = crate::queue::send::recalculate_issue_counts(&db, &issue_id).await;
                    }
                }
            }
            WhatsAppWebhookEvent::InboundText {
                message_id,
                phone_number_id,
                from,
                text,
                media_id,
            } => {
                let Some(phone) = normalize_phone(&from) else {
                    continue;
                };
                // Record 24h customer-service window timestamp on matching endpoint.
                let meta_patch = serde_json::json!({ "lastInboundAt": now }).to_string();
                let _ = db
                    .prepare(
                        "UPDATE subscriber_endpoints
                         SET meta_json = json_patch(meta_json, ?1), updated_at = ?2
                         WHERE channel = 'whatsapp' AND address = ?3 COLLATE NOCASE",
                    )
                    .bind(&[meta_patch.into(), now.clone().into(), phone.clone().into()])?
                    .run()
                    .await;

                match classify_inbound_command(&text) {
                    InboundCommand::OptOut => {
                        let _ = db
                            .batch(vec![
                                db.prepare(
                                    "UPDATE subscriber_endpoints
                                     SET status = 'opted_out', updated_at = ?1
                                     WHERE channel = 'whatsapp' AND address = ?2 COLLATE NOCASE",
                                )
                                .bind(&[now.clone().into(), phone.clone().into()])?,
                                db.prepare(
                                    "UPDATE endpoint_subscriptions
                                     SET status = 'unsubscribed', unsubscribed_at = ?1, updated_at = ?1
                                     WHERE endpoint_id IN (
                                         SELECT id FROM subscriber_endpoints
                                         WHERE channel = 'whatsapp' AND address = ?2 COLLATE NOCASE
                                     )",
                                )
                                .bind(&[now.clone().into(), phone.into()])?,
                            ])
                            .await;
                    }
                    InboundCommand::OptIn => {
                        let _ = db
                            .batch(vec![
                                db.prepare(
                                    "UPDATE subscriber_endpoints
                                     SET status = 'active', verified_at = COALESCE(verified_at, ?1), updated_at = ?1
                                     WHERE channel = 'whatsapp' AND address = ?2 COLLATE NOCASE",
                                )
                                .bind(&[now.clone().into(), phone.clone().into()])?,
                                db.prepare(
                                    "UPDATE endpoint_subscriptions
                                     SET status = 'confirmed',
                                         confirmed_at = COALESCE(confirmed_at, ?1),
                                         unsubscribed_at = NULL,
                                         updated_at = ?1
                                     WHERE endpoint_id IN (
                                         SELECT id FROM subscriber_endpoints
                                         WHERE channel = 'whatsapp' AND address = ?2 COLLATE NOCASE
                                     ) AND status = 'unconfirmed'",
                                )
                                .bind(&[now.clone().into(), phone.into()])?,
                            ])
                            .await;
                    }
                    InboundCommand::None => {
                        if let Err(e) = capture_inbound_message(
                            &env,
                            &db,
                            &phone_number_id,
                            &phone,
                            &message_id,
                            &text,
                            media_id.as_deref(),
                            &now,
                        )
                        .await
                        {
                            console_log!("whatsapp inbound capture failed: {e}");
                        }
                    }
                }
            }
        }
    }

    json_response(&serde_json::json!({ "ok": true }), 200)
}

#[allow(clippy::too_many_arguments)]
async fn capture_inbound_message(
    env: &Env,
    db: &D1Database,
    phone_number_id: &str,
    sender_phone: &str,
    message_id: &str,
    text: &str,
    media_id: Option<&str>,
    now: &str,
) -> Result<()> {
    let trimmed_text = text.trim();
    if trimmed_text.is_empty() && media_id.is_none() {
        return Ok(());
    }
    let rows = db
        .prepare(
            "SELECT i.id, i.org_id, i.config_json, i.secret_encrypted AS input_secret,
                    a.external_id AS acct_phone_number_id, a.secret_encrypted AS acct_secret
             FROM inputs i
             LEFT JOIN accounts a ON a.id = i.account_id
             WHERE i.kind = 'whatsapp_inbound' AND i.enabled = 1",
        )
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let item_key = if !message_id.trim().is_empty() {
        message_id.trim().to_string()
    } else {
        generate_id()
    };
    let published_at = crate::inputs::hugo_git::normalize_date_prefix(now)
        .unwrap_or_else(|| now.chars().take(10).collect());
    let title = trimmed_text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| {
            let mut chars = l.chars();
            let s: String = chars.by_ref().take(90).collect();
            if chars.next().is_some() {
                format!("{}…", s.trim_end())
            } else {
                s
            }
        })
        .unwrap_or_else(|| "WhatsApp Note".to_string());

    for row in &rows {
        let cfg: crate::types::WhatsAppInboundConfig =
            serde_json::from_str(&crate::db::row_str(row, "config_json")).unwrap_or(
                crate::types::WhatsAppInboundConfig {
                    phone_number_id: None,
                    allowed_senders: Vec::new(),
                    limit: 25,
                },
            );
        let expected_pnid = cfg
            .phone_number_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                row_opt_str(row, "acct_phone_number_id")
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|_| "")
            });
        let acct_pnid = row_opt_str(row, "acct_phone_number_id").unwrap_or_default();
        let target_pnid = cfg
            .phone_number_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(acct_pnid.trim());
        let _ = expected_pnid;
        if !target_pnid.is_empty() && !phone_number_id.is_empty() && target_pnid != phone_number_id
        {
            continue;
        }
        // Require explicit allowlist so unsolicited senders cannot inject digest content.
        let allowed = !cfg.allowed_senders.is_empty()
            && cfg.allowed_senders.iter().any(|s| {
                normalize_phone(s)
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(sender_phone))
            });
        if !allowed {
            continue;
        }

        let input_id = crate::db::row_str(row, "id");
        let org_id = crate::db::row_str(row, "org_id");
        let mut media_urls = Vec::new();
        if let Some(mid) = media_id.map(str::trim).filter(|s| !s.is_empty()) {
            let secret_enc =
                row_opt_str(row, "acct_secret").or_else(|| row_opt_str(row, "input_secret"));
            if let Ok(token) = resolve_whatsapp_token(env, secret_enc.as_deref()).await {
                if let Ok(public_url) = mirror_whatsapp_media_to_r2(env, &org_id, mid, &token).await
                {
                    media_urls.push(public_url);
                }
            }
        }
        let media_urls_json = serde_json::to_string(&media_urls).unwrap_or_else(|_| "[]".into());
        let row_id = generate_id();
        db.prepare(
            "INSERT INTO captured_input_items (
                id, org_id, input_id, item_key, title, body, url, media_urls_json,
                sender_address, published_at, created_at
             ) VALUES (?, ?, ?, ?, ?, ?, '', ?, ?, ?, ?)
             ON CONFLICT(input_id, item_key) DO NOTHING",
        )
        .bind(&[
            row_id.into(),
            org_id.into(),
            input_id.into(),
            item_key.as_str().into(),
            title.as_str().into(),
            trimmed_text.into(),
            media_urls_json.into(),
            sender_phone.into(),
            published_at.as_str().into(),
            now.into(),
        ])?
        .run()
        .await?;
    }
    Ok(())
}

async fn mirror_whatsapp_media_to_r2(
    env: &Env,
    org_id: &str,
    media_id: &str,
    access_token: &str,
) -> Result<String> {
    let meta_url = format!(
        "https://graph.facebook.com/{META_API_VERSION}/{}",
        urlencoding::encode(media_id)
    );
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {access_token}"))?;
    let mut init = RequestInit::new();
    init.with_method(Method::Get).with_headers(headers);
    let req = Request::new_with_init(&meta_url, &init)?;
    let mut resp = Fetch::Request(req).send().await?;
    if !(200..300).contains(&resp.status_code()) {
        return Err(Error::from("Failed to resolve WhatsApp media URL"));
    }
    let meta: serde_json::Value = resp.json().await?;
    let Some(dl_url) = meta.get("url").and_then(|v| v.as_str()) else {
        return Err(Error::from("WhatsApp media metadata missing url"));
    };
    let mime = meta
        .get("mime_type")
        .and_then(|v| v.as_str())
        .unwrap_or("image/jpeg");
    let ext = match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };

    let dl_headers = Headers::new();
    dl_headers.set("Authorization", &format!("Bearer {access_token}"))?;
    let mut dl_init = RequestInit::new();
    dl_init.with_method(Method::Get).with_headers(dl_headers);
    let dl_req = Request::new_with_init(dl_url, &dl_init)?;
    let mut dl_resp = Fetch::Request(dl_req).send().await?;
    if !(200..300).contains(&dl_resp.status_code()) {
        return Err(Error::from("Failed to download WhatsApp media bytes"));
    }
    let bytes = dl_resp.bytes().await?;
    let safe_id: String = media_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let key = format!("whatsapp-{org_id}-{safe_id}.{ext}");
    let bucket = env.bucket("MEDIA")?;
    let http_meta = HttpMetadata {
        content_type: Some(mime.to_string()),
        ..Default::default()
    };
    bucket
        .put(&key, bytes)
        .http_metadata(http_meta)
        .execute()
        .await?;
    Ok(format!("{}/media/{key}", public_base_url(env, None)))
}

// ---------------------------------------------------------------------------
// WhatsApp Embedded Signup (modeled after replybots)
// ---------------------------------------------------------------------------

/// `GET /api/whatsapp/signup-config`: issues a one-shot `signup_states` nonce
/// and returns Meta Embedded Signup config for the frontend.
pub async fn handle_signup_config(
    req: &Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let requested_org = crate::db::query_param(req, "orgId");
    let org_id = match crate::db::resolve_admin_org_id(principal, requested_org.as_deref()) {
        Ok(id) => id,
        Err(msg) => return json_error("org_admin_required", msg, 403),
    };
    let app_id = env_opt(env, "META_APP_ID").unwrap_or_default();
    let config_id = env_opt(env, "WHATSAPP_SIGNUP_CONFIG_ID").unwrap_or_default();
    let enabled = !app_id.is_empty() && !config_id.is_empty();
    let state = if enabled {
        let tok = generate_token()?;
        let now = now_iso();
        let exp = now_epoch_secs() + SIGNUP_STATE_TTL_SECS;
        db.prepare(
            "INSERT INTO signup_states (state, org_id, user_id, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&[
            tok.clone().into(),
            org_id.as_str().into(),
            principal.user.id.clone().into(),
            crate::db::js_i64(exp),
            now.into(),
        ])?
        .run()
        .await?;
        Some(tok)
    } else {
        None
    };
    let redirect_uri = format!(
        "{}/api/whatsapp/signup/callback",
        public_base_url(env, None)
    );
    json_response(
        &serde_json::json!({
            "enabled": enabled,
            "appId": app_id,
            "configId": config_id,
            "state": state,
            "redirectUri": redirect_uri,
        }),
        200,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmbeddedSignupCallbackBody {
    state: String,
    code: String,
    #[serde(default)]
    waba_id: Option<String>,
    #[serde(default)]
    phone_number_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// `POST /api/whatsapp/signup/callback`: exchanges Meta Embedded Signup `code`
/// for a token, subscribes the app to the WABA, and upserts a `whatsapp` account.
pub async fn handle_signup_callback(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let body: EmbeddedSignupCallbackBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid signup payload: {e}"), 400),
    };

    // Consume one-shot signup state nonce.
    let now_secs = now_epoch_secs();
    let consumed = db
        .prepare(
            "DELETE FROM signup_states WHERE state = ? AND user_id = ? AND expires_at >= ? RETURNING org_id",
        )
        .bind(&[
            body.state.as_str().into(),
            principal.user.id.as_str().into(),
            crate::db::js_i64(now_secs),
        ])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(consumed) = consumed else {
        return json_error(
            "invalid_state",
            "Signup session expired. Please try again.",
            400,
        );
    };
    let org_id = crate::db::row_str(&consumed, "org_id");
    if let Err(e) = principal.require_org_admin(&org_id) {
        return e.into_response();
    }

    let app_id = env_opt(env, "META_APP_ID").unwrap_or_default();
    let app_secret = secret_async(env, "META_APP_SECRET")
        .await
        .unwrap_or_default();
    if app_id.is_empty() || app_secret.is_empty() {
        return json_error(
            "not_configured",
            "META_APP_ID and META_APP_SECRET must be configured for Embedded Signup.",
            500,
        );
    }

    // Exchange authorization code for access token.
    let exchange_url = format!(
        "https://graph.facebook.com/{META_API_VERSION}/oauth/access_token?client_id={}&client_secret={}&code={}",
        urlencoding::encode(&app_id),
        urlencoding::encode(&app_secret),
        urlencoding::encode(body.code.trim()),
    );
    let mut resp = Fetch::Url(Url::parse(&exchange_url)?).send().await?;
    let status = resp.status_code();
    let token_body: serde_json::Value = resp.json().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return json_error(
            "oauth_failed",
            "Failed to exchange Meta authorization code.",
            502,
        );
    }
    let Some(access_token) = token_body.get("access_token").and_then(|v| v.as_str()) else {
        return json_error(
            "oauth_failed",
            "Meta token exchange returned no access_token.",
            502,
        );
    };

    let waba_id = body
        .waba_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| env_opt(env, "WHATSAPP_WABA_ID"))
        .unwrap_or_default();
    let phone_number_id = body
        .phone_number_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_default();
    if phone_number_id.is_empty() {
        return json_error(
            "missing_phone_number_id",
            "Embedded Signup did not return a WhatsApp phone_number_id.",
            400,
        );
    }

    // Subscribe the Meta app to the WABA webhook if waba_id is known.
    if !waba_id.is_empty() {
        let sub_url =
            format!("https://graph.facebook.com/{META_API_VERSION}/{waba_id}/subscribed_apps");
        let headers = Headers::new();
        headers.set("Authorization", &format!("Bearer {access_token}"))?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post).with_headers(headers);
        if let Ok(sub_req) = Request::new_with_init(&sub_url, &init) {
            let _ = Fetch::Request(sub_req).send().await;
        }
    }

    // Fetch display phone number metadata.
    let meta_url = format!(
        "https://graph.facebook.com/{META_API_VERSION}/{phone_number_id}?fields=display_phone_number,verified_name"
    );
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {access_token}"))?;
    let mut init = RequestInit::new();
    init.with_method(Method::Get).with_headers(headers);
    let mut display_phone = phone_number_id.clone();
    let mut verified_name = String::new();
    if let Ok(meta_req) = Request::new_with_init(&meta_url, &init) {
        if let Ok(mut meta_resp) = Fetch::Request(meta_req).send().await {
            if let Ok(v) = meta_resp.json::<serde_json::Value>().await {
                if let Some(dp) = v.get("display_phone_number").and_then(|x| x.as_str()) {
                    display_phone = dp.to_string();
                }
                if let Some(vn) = v.get("verified_name").and_then(|x| x.as_str()) {
                    verified_name = vn.to_string();
                }
            }
        }
    }

    let account_name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| (!verified_name.is_empty()).then_some(verified_name))
        .unwrap_or_else(|| format!("WhatsApp {display_phone}"));

    let encrypted = encrypt_secret(env, access_token).await?;
    let config_json = serde_json::json!({
        "phoneNumberId": phone_number_id,
        "wabaId": waba_id,
        "templateLang": "en",
    })
    .to_string();
    let now = now_iso();
    let new_id = generate_id();
    db.prepare(
        "INSERT INTO accounts (
            id, org_id, name, channel, provider, delivery_mode, external_id, display_address,
            config_json, secret_encrypted, enabled, status, created_at, updated_at
        ) VALUES (?, ?, ?, 'whatsapp', 'whatsapp_cloud', 'direct', ?, ?, ?, ?, 1, 'active', ?, ?)
        ON CONFLICT(org_id, channel, external_id) WHERE external_id IS NOT NULL AND external_id != ''
        DO UPDATE SET
            name = excluded.name,
            display_address = excluded.display_address,
            config_json = excluded.config_json,
            secret_encrypted = excluded.secret_encrypted,
            enabled = 1,
            status = 'active',
            updated_at = excluded.updated_at",
    )
    .bind(&[
        new_id.into(),
        org_id.as_str().into(),
        account_name.clone().into(),
        phone_number_id.clone().into(),
        display_phone.clone().into(),
        config_json.into(),
        encrypted.into(),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;

    json_response(
        &serde_json::json!({
            "ok": true,
            "name": account_name,
            "phoneNumberId": phone_number_id,
            "displayAddress": display_phone,
        }),
        201,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_template_payload_with_body_and_button() {
        let payload = build_template_payload(
            "+919876543210",
            "weekly_digest",
            "en",
            &["Events".to_string(), "3 new concerts".to_string()],
            Some("events/spring"),
        );
        assert_eq!(payload["to"], "919876543210");
        assert_eq!(payload["type"], "template");
        assert_eq!(payload["template"]["name"], "weekly_digest");
        assert_eq!(
            payload["template"]["components"].as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn parses_webhook_statuses_and_inbound_stop() {
        let raw = br#"{
          "object": "whatsapp_business_account",
          "entry": [{
            "changes": [{
              "field": "messages",
              "value": {
                "metadata": { "phone_number_id": "12345" },
                "statuses": [{ "id": "wamid.1", "status": "delivered" }],
                "messages": [
                  { "id": "wamid.in1", "from": "919876543210", "text": { "body": "STOP" } },
                  { "id": "wamid.in2", "from": "919876543210", "image": { "id": "media_99", "caption": "Event poster" } }
                ]
              }
            }]
          }]
        }"#;
        let events = parse_webhook(raw).unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[0],
            WhatsAppWebhookEvent::Status {
                message_id: "wamid.1".to_string(),
                status: "delivered".to_string(),
                error: None,
            }
        );
        assert_eq!(
            events[1],
            WhatsAppWebhookEvent::InboundText {
                message_id: "wamid.in1".to_string(),
                phone_number_id: "12345".to_string(),
                from: "919876543210".to_string(),
                text: "STOP".to_string(),
                media_id: None,
            }
        );
        assert_eq!(
            events[2],
            WhatsAppWebhookEvent::InboundText {
                message_id: "wamid.in2".to_string(),
                phone_number_id: "12345".to_string(),
                from: "919876543210".to_string(),
                text: "Event poster".to_string(),
                media_id: Some("media_99".to_string()),
            }
        );
        assert_eq!(classify_inbound_command("stop"), InboundCommand::OptOut);
        assert_eq!(classify_inbound_command("START"), InboundCommand::OptIn);
        assert_eq!(classify_inbound_command("hello"), InboundCommand::None);
    }
}

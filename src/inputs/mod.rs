//! Read-only content inputs (`hugo_git`, `instagram_graph`, `whatsapp_inbound`, `whatsapp_channel`).

pub mod hugo_git;
pub mod whatsapp_channel;

use worker::*;

use crate::crypto::decrypt_secret;
use crate::db::{js_i64, row_opt_str, row_str};
use crate::types::{
    ContentItem, HugoGitConfig, InstagramGraphConfig, WhatsAppChannelInputConfig,
    WhatsAppInboundConfig,
};

/// Fetch content items for an input row using its kind, JSON config, optional linked account,
/// and optional decrypted input secret.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_input_items(
    env: &Env,
    db: &D1Database,
    input_id: &str,
    kind: &str,
    account_id: Option<&str>,
    config_json: &str,
    secret: Option<&str>,
) -> Result<Vec<ContentItem>> {
    match kind {
        "hugo_git" => {
            let cfg: HugoGitConfig = serde_json::from_str(config_json)
                .map_err(|e| Error::from(format!("Invalid hugo_git config: {e}")))?;
            hugo_git::fetch_items(db, input_id, &cfg, secret).await
        }
        "instagram_graph" => {
            let cfg: InstagramGraphConfig = serde_json::from_str(config_json)
                .map_err(|e| Error::from(format!("Invalid instagram_graph config: {e}")))?;
            let (ig_user_id, token) =
                resolve_instagram_creds(env, db, account_id, &cfg, secret).await?;
            crate::instagram::fetch_media_items(&ig_user_id, &token, cfg.limit).await
        }
        "whatsapp_inbound" => {
            let cfg: WhatsAppInboundConfig = serde_json::from_str(config_json)
                .map_err(|e| Error::from(format!("Invalid whatsapp_inbound config: {e}")))?;
            fetch_captured_items(db, input_id, cfg.limit).await
        }
        "whatsapp_channel" => {
            let cfg: WhatsAppChannelInputConfig = serde_json::from_str(config_json)
                .map_err(|e| Error::from(format!("Invalid whatsapp_channel config: {e}")))?;
            let token = resolve_optional_account_secret(env, db, account_id, secret).await;
            whatsapp_channel::fetch_items(&cfg, token.as_deref()).await
        }
        other => Err(Error::from(format!("Unsupported input kind: {other}"))),
    }
}

async fn resolve_instagram_creds(
    env: &Env,
    db: &D1Database,
    account_id: Option<&str>,
    cfg: &InstagramGraphConfig,
    input_secret: Option<&str>,
) -> Result<(String, String)> {
    let mut ig_user_id = cfg
        .ig_user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut token = input_secret
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(acct_id) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(row) = db
            .prepare("SELECT external_id, secret_encrypted FROM accounts WHERE id = ? AND channel = 'instagram'")
            .bind(&[acct_id.into()])?
            .first::<serde_json::Value>(None)
            .await?
        {
            if ig_user_id.is_none() {
                ig_user_id = row_opt_str(&row, "external_id").filter(|s| !s.trim().is_empty());
            }
            if token.is_none() {
                if let Some(enc) = row_opt_str(&row, "secret_encrypted") {
                    if let Ok(dec) = decrypt_secret(env, &enc).await {
                        if !dec.trim().is_empty() {
                            token = Some(dec);
                        }
                    }
                }
            }
        }
    }

    let ig_user_id = ig_user_id.ok_or_else(|| {
        Error::from("Instagram input requires a connected Instagram account or igUserId")
    })?;
    let token = token.ok_or_else(|| {
        Error::from("Instagram input requires a connected Instagram account token or access token")
    })?;
    Ok((ig_user_id, token))
}

async fn resolve_optional_account_secret(
    env: &Env,
    db: &D1Database,
    account_id: Option<&str>,
    input_secret: Option<&str>,
) -> Option<String> {
    if let Some(s) = input_secret.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(s.to_string());
    }
    let acct_id = account_id.map(str::trim).filter(|s| !s.is_empty())?;
    let row = db
        .prepare("SELECT secret_encrypted FROM accounts WHERE id = ?")
        .bind(&[acct_id.into()])
        .ok()?
        .first::<serde_json::Value>(None)
        .await
        .ok()??;
    let enc = row_opt_str(&row, "secret_encrypted")?;
    decrypt_secret(env, &enc)
        .await
        .ok()
        .filter(|s| !s.trim().is_empty())
}

async fn fetch_captured_items(
    db: &D1Database,
    input_id: &str,
    limit: usize,
) -> Result<Vec<ContentItem>> {
    let lim = limit.clamp(1, 100) as i64;
    let rows = db
        .prepare(
            "SELECT item_key, title, body, url, media_urls_json, published_at
             FROM captured_input_items
             WHERE input_id = ?
             ORDER BY published_at DESC, created_at DESC
             LIMIT ?",
        )
        .bind(&[input_id.into(), js_i64(lim)])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let items = rows
        .iter()
        .map(|r| {
            let media_urls: Vec<String> = row_opt_str(r, "media_urls_json")
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            ContentItem {
                item_key: row_str(r, "item_key"),
                title: row_str(r, "title"),
                url: row_str(r, "url"),
                published_at: row_opt_str(r, "published_at"),
                event_date: None,
                summary: row_str(r, "body"),
                tags: Vec::new(),
                media_urls,
            }
        })
        .collect();
    Ok(items)
}

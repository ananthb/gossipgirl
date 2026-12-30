//! WhatsApp Channel / Group HTTP bridge input (e.g. WAHA or custom gateway).
//!
//! Polls `GET {api_base}/channels/{channel_id}/messages?limit={limit}` and maps
//! recent posts into `ContentItem`s for scheduled digests and campaigns.

use worker::*;

use crate::inputs::hugo_git::normalize_date_prefix;
use crate::types::{ContentItem, WhatsAppChannelInputConfig};

/// Fetch recent posts from a WhatsApp Channel/Group HTTP bridge.
pub async fn fetch_items(
    cfg: &WhatsAppChannelInputConfig,
    token: Option<&str>,
) -> Result<Vec<ContentItem>> {
    let base = cfg.api_base.trim().trim_end_matches('/');
    let channel_id = cfg.channel_id.trim();
    if base.is_empty() || channel_id.is_empty() {
        return Err(Error::from(
            "WhatsApp Channel input requires apiBase and channelId",
        ));
    }
    let limit = cfg.limit.clamp(1, 50);
    let url = format!(
        "{base}/channels/{}/messages?limit={limit}",
        urlencoding::encode(channel_id)
    );
    let headers = Headers::new();
    headers.set("Accept", "application/json")?;
    headers.set("User-Agent", "gossipgirl/0.1")?;
    if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) {
        headers.set("Authorization", &format!("Bearer {tok}"))?;
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Get).with_headers(headers);
    let req = Request::new_with_init(&url, &init)?;
    let mut resp = Fetch::Request(req).send().await?;
    let status = resp.status_code();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        let preview: String = text.chars().take(300).collect();
        return Err(Error::from(format!(
            "WhatsApp Channel bridge HTTP {status}: {preview}"
        )));
    }
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| Error::from(format!("Invalid WhatsApp Channel JSON: {e}")))?;
    Ok(parse_bridge_messages(&value))
}

/// Normalize common WhatsApp bridge message payloads (`{ messages: [...] }`, `{ items: [...] }`,
/// `{ data: [...] }`, or bare JSON array) into `ContentItem`s.
pub fn parse_bridge_messages(value: &serde_json::Value) -> Vec<ContentItem> {
    let arr = value
        .as_array()
        .or_else(|| value.get("messages").and_then(|v| v.as_array()))
        .or_else(|| value.get("items").and_then(|v| v.as_array()))
        .or_else(|| value.get("data").and_then(|v| v.as_array()));
    let Some(arr) = arr else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for msg in arr {
        let id = msg
            .get("id")
            .or_else(|| msg.get("messageId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(id) = id else {
            continue;
        };
        let body = msg
            .get("text")
            .or_else(|| msg.get("body"))
            .or_else(|| msg.get("caption"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut media_urls = Vec::new();
        if let Some(urls) = msg.get("mediaUrls").and_then(|v| v.as_array()) {
            for u in urls {
                if let Some(s) = u.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    media_urls.push(s.to_string());
                }
            }
        }
        if let Some(u) = msg
            .get("mediaUrl")
            .or_else(|| msg.get("media").and_then(|m| m.get("url")))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !media_urls.iter().any(|x| x == u) {
                media_urls.push(u.to_string());
            }
        }
        if body.is_empty() && media_urls.is_empty() {
            continue;
        }
        let title = msg
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| first_line_title(&body, "WhatsApp Update"));
        let published_at = msg
            .get("publishedAt")
            .or_else(|| msg.get("createdAt"))
            .or_else(|| msg.get("timestamp"))
            .and_then(|v| v.as_str())
            .and_then(normalize_date_prefix);
        let url = msg
            .get("url")
            .or_else(|| msg.get("permalink"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        items.push(ContentItem {
            item_key: id.to_string(),
            title,
            url,
            published_at,
            event_date: None,
            summary: body,
            tags: Vec::new(),
            media_urls,
        });
    }
    items
}

fn first_line_title(text: &str, fallback: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or(fallback);
    let mut chars = line.chars();
    let snippet: String = chars.by_ref().take(90).collect();
    if chars.next().is_some() {
        format!("{}…", snippet.trim_end())
    } else {
        snippet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bridge_messages_with_media_and_dates() {
        let payload = serde_json::json!({
            "messages": [
                {
                    "id": "wa_101",
                    "body": "Weekend Concert Announced\nDoors open at 6 PM.",
                    "createdAt": "2026-10-19T10:00:00Z",
                    "mediaUrl": "https://cdn.example.com/poster.jpg",
                    "url": "https://whatsapp.com/channel/abc/101"
                }
            ]
        });
        let items = parse_bridge_messages(&payload);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item_key, "wa_101");
        assert_eq!(items[0].title, "Weekend Concert Announced");
        assert_eq!(items[0].published_at.as_deref(), Some("2026-10-19"));
        assert_eq!(
            items[0].media_urls,
            vec!["https://cdn.example.com/poster.jpg"]
        );
    }
}

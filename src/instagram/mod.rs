//! Meta Business Login OAuth, Instagram Graph API media input, and Content Publishing output.
//!
//! Uses Meta Business Login (`META_APP_ID` / `META_APP_SECRET`) via Facebook Pages linked to
//! Instagram Professional (Business/Creator) accounts, storing encrypted 60-day long-lived
//! tokens on `accounts` (`channel = 'instagram'`, `provider = 'instagram_graph'`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::crypto::{decrypt_secret, encrypt_secret};
use crate::db::{js_i64, query_param, resolve_admin_org_id, row_opt_str, row_str};
use crate::helpers::{
    env_opt, generate_id, generate_token, json_error, json_response, now_epoch_secs, now_iso,
    public_base_url, secret_async,
};
use crate::inputs::hugo_git::normalize_date_prefix;
use crate::types::ContentItem;

pub const META_GRAPH_VERSION: &str = "v21.0";
const OAUTH_STATE_TTL_SECS: i64 = 600;
const INSTAGRAM_CAPTION_MAX_CHARS: usize = 2_200;
const LONG_LIVED_TOKEN_FALLBACK_SECS: i64 = 60 * 24 * 3600;
const REFRESH_WINDOW_SECS: i64 = 10 * 24 * 3600;

/// Meta Business Login scopes needed for Instagram Graph API read + publish.
const META_BUSINESS_SCOPES: &str =
    "instagram_basic,instagram_content_publish,pages_show_list,pages_read_engagement";

fn iso_from_epoch_secs(epoch_secs: i64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(
        (epoch_secs as f64) * 1000.0,
    ));
    d.to_iso_string().into()
}

fn redirect_response(location: &str) -> Result<Response> {
    let headers = Headers::new();
    headers.set("Location", location)?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::empty()?.with_status(302).with_headers(headers))
}

// ---------------------------------------------------------------------------
// Meta Business Login OAuth (`/api/instagram/oauth/start` & `/callback`)
// ---------------------------------------------------------------------------

/// `GET /api/instagram/oauth/start?orgId=...`: issues a one-shot `signup_states` nonce
/// and returns the Meta Business Login authorization URL for Instagram Business accounts.
pub async fn handle_oauth_start(
    req: &Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let requested_org = query_param(req, "orgId");
    let org_id = match resolve_admin_org_id(principal, requested_org.as_deref()) {
        Ok(id) => id,
        Err(msg) => return json_error("org_admin_required", msg, 403),
    };
    let app_id = env_opt(env, "META_APP_ID").unwrap_or_default();
    let has_secret = secret_async(env, "META_APP_SECRET")
        .await
        .is_some_and(|s| !s.trim().is_empty());
    let redirect_uri = format!(
        "{}/api/instagram/oauth/callback",
        public_base_url(env, None)
    );
    if app_id.is_empty() || !has_secret {
        return json_response(
            &serde_json::json!({
                "enabled": false,
                "authUrl": serde_json::Value::Null,
                "redirectUri": redirect_uri,
            }),
            200,
        );
    }

    let state = generate_token()?;
    let now = now_iso();
    let exp = now_epoch_secs() + OAUTH_STATE_TTL_SECS;
    db.prepare(
        "INSERT INTO signup_states (state, org_id, user_id, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&[
        state.as_str().into(),
        org_id.as_str().into(),
        principal.user.id.as_str().into(),
        js_i64(exp),
        now.into(),
    ])?
    .run()
    .await?;

    let mut auth_url = format!(
        "https://www.facebook.com/{META_GRAPH_VERSION}/dialog/oauth?client_id={}&redirect_uri={}&state={}&response_type=code&scope={}",
        urlencoding::encode(&app_id),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(&state),
        urlencoding::encode(META_BUSINESS_SCOPES),
    );
    if let Some(config_id) = env_opt(env, "INSTAGRAM_LOGIN_CONFIG_ID") {
        auth_url.push_str(&format!("&config_id={}", urlencoding::encode(&config_id)));
    }

    json_response(
        &serde_json::json!({
            "enabled": true,
            "authUrl": auth_url,
            "redirectUri": redirect_uri,
        }),
        200,
    )
}

/// `GET /api/instagram/oauth/callback`: exchanges Meta OAuth `code` for a 60-day long-lived
/// token, discovers all Facebook Pages linked to Instagram Business accounts, and upserts them
/// into `accounts` (`channel = 'instagram'`, `provider = 'instagram_graph'`).
pub async fn handle_oauth_callback(
    req: &Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
) -> Result<Response> {
    let url = req.url()?;
    let mut code = None;
    let mut state = None;
    let mut error_msg = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => state = Some(v.into_owned()),
            "error_description" | "error" => {
                if error_msg.is_none() {
                    error_msg = Some(v.into_owned());
                }
            }
            _ => {}
        }
    }
    if let Some(err) = error_msg {
        return redirect_response(&format!(
            "/subscribers?instagram_error={}",
            urlencoding::encode(&err)
        ));
    }
    let (Some(code), Some(state)) = (code, state) else {
        return json_error("invalid_callback", "Missing OAuth code or state.", 400);
    };

    let now_secs = now_epoch_secs();
    let consumed = db
        .prepare(
            "DELETE FROM signup_states WHERE state = ? AND user_id = ? AND expires_at >= ? RETURNING org_id",
        )
        .bind(&[
            state.as_str().into(),
            principal.user.id.as_str().into(),
            js_i64(now_secs),
        ])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(consumed) = consumed else {
        return json_error("invalid_state", "Instagram OAuth session expired.", 400);
    };
    let org_id = row_str(&consumed, "org_id");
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
            "META_APP_ID and META_APP_SECRET must be configured.",
            500,
        );
    }
    let redirect_uri = format!(
        "{}/api/instagram/oauth/callback",
        public_base_url(env, None)
    );

    // 1. Exchange code for short-lived user token.
    let short_url = format!(
        "https://graph.facebook.com/{META_GRAPH_VERSION}/oauth/access_token?client_id={}&redirect_uri={}&client_secret={}&code={}",
        urlencoding::encode(&app_id),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(&app_secret),
        urlencoding::encode(code.trim()),
    );
    let short_json = fetch_json_get(&short_url, None).await?;
    let Some(short_token) = short_json.get("access_token").and_then(|v| v.as_str()) else {
        return json_error("oauth_failed", "Meta returned no access_token.", 502);
    };

    // 2. Exchange short-lived token for a 60-day long-lived user token.
    let long_url = format!(
        "https://graph.facebook.com/{META_GRAPH_VERSION}/oauth/access_token?grant_type=fb_exchange_token&client_id={}&client_secret={}&fb_exchange_token={}",
        urlencoding::encode(&app_id),
        urlencoding::encode(&app_secret),
        urlencoding::encode(short_token),
    );
    let (user_token, expires_in) = match fetch_json_get(&long_url, None).await {
        Ok(v) => {
            let tok = v
                .get("access_token")
                .and_then(|x| x.as_str())
                .unwrap_or(short_token)
                .to_string();
            let exp = v
                .get("expires_in")
                .and_then(|x| x.as_i64())
                .unwrap_or(LONG_LIVED_TOKEN_FALLBACK_SECS);
            (tok, exp)
        }
        Err(_) => (short_token.to_string(), LONG_LIVED_TOKEN_FALLBACK_SECS),
    };
    let token_expires_at = iso_from_epoch_secs(now_secs + expires_in.max(3600));

    // 3. Discover Facebook Pages with linked Instagram Business accounts.
    let pages_url = format!(
        "https://graph.facebook.com/{META_GRAPH_VERSION}/me/accounts?fields=id,name,access_token,instagram_business_account{{id,username,name,profile_picture_url}}&limit=50"
    );
    let pages_json = fetch_json_get(&pages_url, Some(&user_token)).await?;
    let ig_accounts = extract_instagram_business_accounts(&pages_json);
    if ig_accounts.is_empty() {
        return redirect_response(
            "/subscribers?instagram_error=No+Instagram+Business+account+linked+to+your+Facebook+Pages",
        );
    }

    let now = now_iso();
    for ig in &ig_accounts {
        let token_to_store = ig
            .page_access_token
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&user_token);
        let encrypted = encrypt_secret(env, token_to_store).await?;
        let display = if !ig.username.is_empty() {
            format!("@{}", ig.username.trim_start_matches('@'))
        } else {
            ig.ig_user_id.clone()
        };
        let acct_name = if !ig.name.is_empty() {
            format!("{} ({display})", ig.name)
        } else {
            format!("Instagram {display}")
        };
        let config_json = serde_json::json!({
            "igUserId": ig.ig_user_id,
            "username": ig.username,
            "pageId": ig.page_id,
            "pageName": ig.page_name,
        })
        .to_string();
        let new_id = generate_id();
        db.prepare(
            "INSERT INTO accounts (
                id, org_id, name, channel, provider, delivery_mode, external_id, display_address,
                config_json, secret_encrypted, token_expires_at, enabled, status, created_at, updated_at
             ) VALUES (?, ?, ?, 'instagram', 'instagram_graph', 'broadcast', ?, ?, ?, ?, ?, 1, 'active', ?, ?)
             ON CONFLICT(org_id, channel, external_id) WHERE external_id IS NOT NULL AND external_id != ''
             DO UPDATE SET
                name = excluded.name,
                display_address = excluded.display_address,
                config_json = excluded.config_json,
                secret_encrypted = excluded.secret_encrypted,
                token_expires_at = excluded.token_expires_at,
                enabled = 1,
                status = 'active',
                updated_at = excluded.updated_at",
        )
        .bind(&[
            new_id.into(),
            org_id.as_str().into(),
            acct_name.into(),
            ig.ig_user_id.as_str().into(),
            display.into(),
            config_json.into(),
            encrypted.into(),
            token_expires_at.as_str().into(),
            now.as_str().into(),
            now.as_str().into(),
        ])?
        .run()
        .await?;
    }

    redirect_response(&format!(
        "/subscribers?instagram=connected&count={}",
        ig_accounts.len()
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DiscoveredInstagramAccount {
    ig_user_id: String,
    username: String,
    name: String,
    page_id: String,
    page_name: String,
    page_access_token: Option<String>,
}

fn extract_instagram_business_accounts(
    pages_json: &serde_json::Value,
) -> Vec<DiscoveredInstagramAccount> {
    let mut out = Vec::new();
    let Some(data) = pages_json.get("data").and_then(|v| v.as_array()) else {
        return out;
    };
    for page in data {
        let Some(ig) = page.get("instagram_business_account") else {
            continue;
        };
        let Some(ig_id) = ig
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        out.push(DiscoveredInstagramAccount {
            ig_user_id: ig_id.to_string(),
            username: ig
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
            name: ig
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
            page_id: page
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
            page_name: page
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
            page_access_token: page
                .get("access_token")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        });
    }
    out
}

/// Refresh Instagram long-lived tokens expiring within 10 days (called from hourly cron).
pub async fn refresh_expiring_tokens(env: &Env, db: &D1Database) -> Result<()> {
    let app_id = env_opt(env, "META_APP_ID").unwrap_or_default();
    let app_secret = secret_async(env, "META_APP_SECRET")
        .await
        .unwrap_or_default();
    if app_id.is_empty() || app_secret.is_empty() {
        return Ok(());
    }
    let cutoff = iso_from_epoch_secs(now_epoch_secs() + REFRESH_WINDOW_SECS);
    let rows = db
        .prepare(
            "SELECT id, secret_encrypted FROM accounts
             WHERE channel = 'instagram' AND provider = 'instagram_graph'
               AND enabled = 1 AND secret_encrypted IS NOT NULL
               AND token_expires_at IS NOT NULL AND token_expires_at <= ?",
        )
        .bind(&[cutoff.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;

    for row in &rows {
        let id = row_str(row, "id");
        let Some(enc) = row_opt_str(row, "secret_encrypted") else {
            continue;
        };
        let Ok(tok) = decrypt_secret(env, &enc).await else {
            continue;
        };
        let url = format!(
            "https://graph.facebook.com/{META_GRAPH_VERSION}/oauth/access_token?grant_type=fb_exchange_token&client_id={}&client_secret={}&fb_exchange_token={}",
            urlencoding::encode(&app_id),
            urlencoding::encode(&app_secret),
            urlencoding::encode(&tok),
        );
        if let Ok(resp) = fetch_json_get(&url, None).await {
            if let Some(new_tok) = resp.get("access_token").and_then(|v| v.as_str()) {
                let expires_in = resp
                    .get("expires_in")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(LONG_LIVED_TOKEN_FALLBACK_SECS);
                let new_exp = iso_from_epoch_secs(now_epoch_secs() + expires_in.max(3600));
                if let Ok(new_enc) = encrypt_secret(env, new_tok).await {
                    let _ = db
                        .prepare(
                            "UPDATE accounts SET secret_encrypted = ?, token_expires_at = ?, updated_at = ? WHERE id = ?",
                        )
                        .bind(&[new_enc.into(), new_exp.into(), now_iso().into(), id.into()])?
                        .run()
                        .await;
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Instagram Graph API Input (`fetch_media_items`)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct IgMediaListResponse {
    #[serde(default)]
    data: Vec<IgMediaItem>,
}

#[derive(Deserialize)]
struct IgMediaItem {
    id: String,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    media_type: Option<String>,
    #[serde(default)]
    media_url: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    permalink: Option<String>,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    children: Option<IgChildren>,
}

#[derive(Deserialize)]
struct IgChildren {
    #[serde(default)]
    data: Vec<IgChildItem>,
}

#[derive(Deserialize)]
struct IgChildItem {
    #[serde(default)]
    media_url: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
}

/// Fetch recent Instagram posts from an Instagram Business account as `ContentItem`s.
pub async fn fetch_media_items(
    ig_user_id: &str,
    access_token: &str,
    limit: usize,
) -> Result<Vec<ContentItem>> {
    let ig_id = ig_user_id.trim();
    if ig_id.is_empty() {
        return Err(Error::from("Instagram user ID (igUserId) is required"));
    }
    let lim = limit.clamp(1, 50);
    let url = format!(
        "https://graph.facebook.com/{META_GRAPH_VERSION}/{}/media?fields=id,caption,media_type,media_url,thumbnail_url,permalink,timestamp,children{{media_url,thumbnail_url}}&limit={lim}",
        urlencoding::encode(ig_id),
    );
    let body = fetch_json_get(&url, Some(access_token)).await?;
    parse_media_list_response(&body)
}

fn parse_media_list_response(value: &serde_json::Value) -> Result<Vec<ContentItem>> {
    let parsed: IgMediaListResponse = serde_json::from_value(value.clone())
        .map_err(|e| Error::from(format!("Invalid Instagram media response: {e}")))?;
    let mut items = Vec::with_capacity(parsed.data.len());
    for post in parsed.data {
        let caption = post.caption.unwrap_or_default().trim().to_string();
        let title = caption_to_title(&caption);
        let published_at = post.timestamp.as_deref().and_then(normalize_date_prefix);
        let mut media_urls = Vec::new();
        if let Some(children) = post.children {
            for child in children.data {
                if let Some(u) = child
                    .media_url
                    .or(child.thumbnail_url)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                {
                    media_urls.push(u);
                }
            }
        }
        if media_urls.is_empty() {
            let primary = if post.media_type.as_deref() == Some("VIDEO") {
                post.thumbnail_url.or(post.media_url)
            } else {
                post.media_url.or(post.thumbnail_url)
            };
            if let Some(u) = primary
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                media_urls.push(u);
            }
        }
        let tags = extract_hashtags(&caption);
        items.push(ContentItem {
            item_key: post.id,
            title,
            url: post.permalink.unwrap_or_default(),
            published_at,
            event_date: None,
            summary: caption,
            tags,
            media_urls,
        });
    }
    Ok(items)
}

fn caption_to_title(caption: &str) -> String {
    let first_line = caption
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Instagram Post");
    let mut chars = first_line.chars();
    let snippet: String = chars.by_ref().take(90).collect();
    if chars.next().is_some() {
        format!("{}…", snippet.trim_end())
    } else {
        snippet
    }
}

fn extract_hashtags(caption: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for word in caption.split_whitespace() {
        if let Some(raw) = word.strip_prefix('#') {
            let clean: String = raw
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !clean.is_empty() && !tags.iter().any(|t: &String| t.eq_ignore_ascii_case(&clean)) {
                tags.push(clean);
            }
        }
    }
    tags
}

// ---------------------------------------------------------------------------
// Instagram Content Publishing Output (`publish_instagram_post`)
// ---------------------------------------------------------------------------

/// Truncate an Instagram caption to the platform's 2,200-character limit.
pub fn truncate_caption(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let snippet: String = chars.by_ref().take(INSTAGRAM_CAPTION_MAX_CHARS).collect();
    if chars.next().is_some() {
        let mut s: String = snippet
            .chars()
            .take(INSTAGRAM_CAPTION_MAX_CHARS - 1)
            .collect();
        s.push('…');
        s
    } else {
        snippet
    }
}

/// Extract `https://` image URLs from Markdown `![alt](url)` syntax as a fallback
/// when an Instagram issue variant has no explicit `mediaUrls`.
pub fn extract_markdown_image_urls(markdown: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut rest = markdown;
    while let Some(start) = rest.find("![") {
        rest = &rest[start + 2..];
        let Some(mid) = rest.find("](") else {
            break;
        };
        rest = &rest[mid + 2..];
        let Some(end) = rest.find(')') else {
            break;
        };
        let candidate = rest[..end].split_whitespace().next().unwrap_or("").trim();
        if (candidate.starts_with("https://") || candidate.starts_with("http://"))
            && !urls.iter().any(|u| u == candidate)
        {
            urls.push(candidate.to_string());
        }
        rest = &rest[end + 1..];
    }
    urls
}

/// Publish a single-image or carousel (2–10 images) post to an Instagram Business account.
/// Returns the published Instagram media ID.
pub async fn publish_instagram_post(
    ig_user_id: &str,
    access_token: &str,
    caption: &str,
    media_urls: &[String],
) -> Result<Option<String>> {
    let ig_id = ig_user_id.trim();
    if ig_id.is_empty() {
        return Err(Error::from("Instagram account has no igUserId configured"));
    }
    let valid_urls: Vec<&str> = media_urls
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .take(10)
        .collect();
    if valid_urls.is_empty() {
        return Err(Error::from(
            "Instagram publishing requires at least one public image URL (attach an image or add one in the Instagram variant).",
        ));
    }

    let caption = truncate_caption(caption);
    let creation_id = if valid_urls.len() == 1 {
        let payload = serde_json::json!({
            "image_url": valid_urls[0],
            "caption": caption,
        });
        create_media_container(ig_id, access_token, &payload).await?
    } else {
        let mut child_ids = Vec::with_capacity(valid_urls.len());
        for url in valid_urls {
            let child_payload = serde_json::json!({
                "image_url": url,
                "is_carousel_item": true,
            });
            child_ids.push(create_media_container(ig_id, access_token, &child_payload).await?);
        }
        let carousel_payload = serde_json::json!({
            "media_type": "CAROUSEL",
            "children": child_ids.join(","),
            "caption": caption,
        });
        create_media_container(ig_id, access_token, &carousel_payload).await?
    };

    let publish_url = format!(
        "https://graph.facebook.com/{META_GRAPH_VERSION}/{}/media_publish",
        urlencoding::encode(ig_id),
    );
    let publish_body = serde_json::json!({ "creation_id": creation_id });
    let published = post_json(&publish_url, access_token, &publish_body).await?;
    Ok(published
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::to_string))
}

async fn create_media_container(
    ig_user_id: &str,
    access_token: &str,
    payload: &serde_json::Value,
) -> Result<String> {
    let url = format!(
        "https://graph.facebook.com/{META_GRAPH_VERSION}/{}/media",
        urlencoding::encode(ig_user_id),
    );
    let resp = post_json(&url, access_token, payload).await?;
    resp.get("id")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| Error::from("Instagram container creation returned no id"))
}

async fn fetch_json_get(url: &str, bearer: Option<&str>) -> Result<serde_json::Value> {
    let headers = Headers::new();
    headers.set("Accept", "application/json")?;
    if let Some(tok) = bearer.filter(|s| !s.trim().is_empty()) {
        headers.set("Authorization", &format!("Bearer {tok}"))?;
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Get).with_headers(headers);
    let req = Request::new_with_init(url, &init)?;
    let mut resp = Fetch::Request(req).send().await?;
    let status = resp.status_code();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        let preview: String = text.chars().take(300).collect();
        return Err(Error::from(format!(
            "Instagram Graph API HTTP {status}: {preview}"
        )));
    }
    serde_json::from_str(&text)
        .map_err(|e| Error::from(format!("Invalid Instagram JSON response: {e}")))
}

async fn post_json(
    url: &str,
    access_token: &str,
    payload: &serde_json::Value,
) -> Result<serde_json::Value> {
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {access_token}"))?;
    headers.set("Content-Type", "application/json")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(wasm_bindgen::JsValue::from_str(&payload.to_string())));
    let req = Request::new_with_init(url, &init)?;
    let mut resp = Fetch::Request(req).send().await?;
    let status = resp.status_code();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        let preview: String = text.chars().take(300).collect();
        return Err(Error::from(format!(
            "Instagram Publish API HTTP {status}: {preview}"
        )));
    }
    serde_json::from_str(&text)
        .map_err(|e| Error::from(format!("Invalid Instagram publish JSON: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_instagram_media_list_and_carousel_children() {
        let payload = serde_json::json!({
            "data": [
                {
                    "id": "1790001",
                    "caption": "Spring Recital Highlights\nFull evening of music #concert #carnatic",
                    "media_type": "CAROUSEL_ALBUM",
                    "permalink": "https://www.instagram.com/p/abc123/",
                    "timestamp": "2026-10-18T14:20:00+0000",
                    "children": {
                        "data": [
                            { "media_url": "https://cdn.example.com/1.jpg" },
                            { "media_url": "https://cdn.example.com/2.jpg" }
                        ]
                    }
                },
                {
                    "id": "1790002",
                    "caption": "Rehearsal reel",
                    "media_type": "VIDEO",
                    "thumbnail_url": "https://cdn.example.com/thumb.jpg",
                    "permalink": "https://www.instagram.com/reel/xyz/",
                    "timestamp": "2026-10-17T09:00:00+0000"
                }
            ]
        });
        let items = parse_media_list_response(&payload).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Spring Recital Highlights");
        assert_eq!(items[0].published_at.as_deref(), Some("2026-10-18"));
        assert_eq!(items[0].tags, vec!["concert", "carnatic"]);
        assert_eq!(
            items[0].media_urls,
            vec![
                "https://cdn.example.com/1.jpg",
                "https://cdn.example.com/2.jpg"
            ]
        );
        assert_eq!(
            items[1].media_urls,
            vec!["https://cdn.example.com/thumb.jpg"]
        );
    }

    #[test]
    fn extracts_linked_instagram_business_accounts_from_pages() {
        let pages = serde_json::json!({
            "data": [
                {
                    "id": "pg_1",
                    "name": "Lila Page",
                    "access_token": "EAA_page",
                    "instagram_business_account": {
                        "id": "17841400001",
                        "username": "lilaartscentre",
                        "name": "Lila Arts Centre"
                    }
                },
                {
                    "id": "pg_2",
                    "name": "Unlinked Page"
                }
            ]
        });
        let found = extract_instagram_business_accounts(&pages);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ig_user_id, "17841400001");
        assert_eq!(found[0].username, "lilaartscentre");
        assert_eq!(found[0].page_access_token.as_deref(), Some("EAA_page"));
    }

    #[test]
    fn extracts_markdown_images_and_truncates_long_captions() {
        let md = "Hello!\n![poster](https://lists.example.com/media/a.jpg)\n![two](https://lists.example.com/media/b.png \"title\")";
        let urls = extract_markdown_image_urls(md);
        assert_eq!(
            urls,
            vec![
                "https://lists.example.com/media/a.jpg",
                "https://lists.example.com/media/b.png"
            ]
        );
        let long = "a".repeat(2500);
        let truncated = truncate_caption(&long);
        assert_eq!(truncated.chars().count(), INSTAGRAM_CAPTION_MAX_CHARS);
        assert!(truncated.ends_with('…'));
    }
}

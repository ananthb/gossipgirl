//! Hugo Git repository content input (GitHub and Forgejo REST APIs).

use std::collections::{HashMap, HashSet};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Deserialize;
use worker::*;

use crate::db::{js_opt_str, row_opt_str, row_str};
use crate::helpers::now_iso;
use crate::types::{ContentItem, GitProvider, HugoGitConfig};

const MAX_NEW_BLOB_FETCHES: usize = 35;

#[derive(Deserialize)]
struct GitTreeResponse {
    tree: Vec<GitTreeEntry>,
    #[serde(default)]
    truncated: bool,
}

#[derive(Deserialize)]
struct GitTreeEntry {
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
    #[serde(default)]
    sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MatchedBlob {
    path: String,
    sha: String,
    content_prefix: String,
}

#[derive(Deserialize)]
struct GitContentResponse {
    content: Option<String>,
    encoding: Option<String>,
}

/// Validate a [`HugoGitConfig`] before saving it.
pub fn validate_config(cfg: &HugoGitConfig) -> std::result::Result<(), String> {
    let repo = cfg.repo.trim();
    let Some((owner, name)) = repo.split_once('/') else {
        return Err("repo must be in owner/name format.".to_string());
    };
    if owner.is_empty()
        || name.is_empty()
        || name.contains('/')
        || repo.chars().any(char::is_whitespace)
    {
        return Err(
            "repo must be in owner/name format with two non-empty segments and no whitespace."
                .to_string(),
        );
    }
    if cfg.branch.trim().is_empty() {
        return Err("branch must not be empty.".to_string());
    }
    if let Some(api_base) = cfg
        .api_base
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !api_base.starts_with("http://") && !api_base.starts_with("https://") {
            return Err("apiBase must start with http:// or https://.".to_string());
        }
    }
    let site_base = cfg.site_base_url.trim();
    if !site_base.is_empty()
        && !site_base.starts_with("http://")
        && !site_base.starts_with("https://")
    {
        return Err("siteBaseUrl must start with http:// or https://.".to_string());
    }
    Ok(())
}

/// Fetch and parse Markdown content items from a GitHub or Forgejo Hugo repo,
/// reusing D1-cached parsed blobs by `(input_id, path, blob_sha)`.
pub async fn fetch_items(
    db: &D1Database,
    input_id: &str,
    cfg: &HugoGitConfig,
    token: Option<&str>,
) -> Result<Vec<ContentItem>> {
    let repo = cfg.repo.trim().trim_matches('/');
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| Error::from("repo must be in owner/name format"))?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return Err(Error::from("repo must be in owner/name format"));
    }

    let api_base = resolve_api_base(cfg.provider, cfg.api_base.as_deref());
    let branch_enc = urlencoding::encode(cfg.branch.trim());
    let tree_url = match cfg.provider {
        GitProvider::Github => {
            format!("{api_base}/repos/{owner}/{name}/git/trees/{branch_enc}?recursive=1")
        }
        GitProvider::Forgejo => {
            format!("{api_base}/api/v1/repos/{owner}/{name}/git/trees/{branch_enc}?recursive=1")
        }
    };

    let tree: GitTreeResponse = get_json(&tree_url, cfg.provider, token).await?;
    let candidates = select_candidate_blobs(tree.tree, cfg);

    let cached_rows = db
        .prepare("SELECT path, blob_sha, item_json FROM hugo_blob_cache WHERE input_id = ?")
        .bind(&[input_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let mut cache: HashMap<String, (String, Option<String>)> =
        HashMap::with_capacity(cached_rows.len());
    for row in &cached_rows {
        let path = row_str(row, "path");
        let sha = row_str(row, "blob_sha");
        let item_json = row_opt_str(row, "item_json");
        if !path.is_empty() {
            cache.insert(path, (sha, item_json));
        }
    }

    let live_paths: HashSet<String> = candidates.iter().map(|b| b.path.clone()).collect();

    let mut items = Vec::new();
    let mut to_fetch = Vec::new();
    for blob in candidates {
        if !blob.sha.is_empty() {
            if let Some((cached_sha, cached_json)) = cache.get(&blob.path) {
                if cached_sha == &blob.sha {
                    match cached_json {
                        Some(json) => {
                            if let Ok(item) = serde_json::from_str::<ContentItem>(json) {
                                items.push(item);
                                continue;
                            }
                        }
                        None => {
                            // Cached as draft or ignored document.
                            continue;
                        }
                    }
                }
            }
        }
        to_fetch.push(blob);
    }

    // Prioritize uncached blobs in reverse path order (e.g. 2026/... before older posts)
    // and cap fresh HTTP fetches per invocation to stay comfortably within Cloudflare
    // Workers' 50-subrequest limit across multi-input digests and Workers AI.
    to_fetch.sort_by(|a, b| b.path.cmp(&a.path));
    to_fetch.truncate(MAX_NEW_BLOB_FETCHES);

    let now = now_iso();
    let mut cache_writes: Vec<D1PreparedStatement> = Vec::new();

    for blob in to_fetch {
        let encoded_path = blob
            .path
            .split('/')
            .map(|seg| urlencoding::encode(seg).into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let content_url = match cfg.provider {
            GitProvider::Github => {
                format!("{api_base}/repos/{owner}/{name}/contents/{encoded_path}?ref={branch_enc}")
            }
            GitProvider::Forgejo => {
                format!(
                    "{api_base}/api/v1/repos/{owner}/{name}/contents/{encoded_path}?ref={branch_enc}"
                )
            }
        };

        let file_resp: GitContentResponse = match get_json(&content_url, cfg.provider, token).await
        {
            Ok(r) => r,
            Err(e) => {
                console_log!("hugo_git: failed to fetch {}: {e}", blob.path);
                continue;
            }
        };

        let Some(content_raw) = file_resp.content else {
            continue;
        };
        let bytes = if file_resp.encoding.as_deref() == Some("base64") {
            let cleaned: String = content_raw.chars().filter(|c| !c.is_whitespace()).collect();
            match STANDARD.decode(cleaned) {
                Ok(b) => b,
                Err(_) => continue,
            }
        } else {
            content_raw.into_bytes()
        };

        let Ok(markdown) = String::from_utf8(bytes) else {
            continue;
        };
        let parsed = parse_hugo_document_with_prefix(
            &markdown,
            &blob.path,
            &blob.content_prefix,
            &cfg.site_base_url,
        );
        let item_json = match &parsed {
            Some(item) => Some(serde_json::to_string(item)?),
            None => None,
        };
        if let Some(item) = parsed {
            items.push(item);
        }
        if !blob.sha.is_empty() {
            cache_writes.push(
                db.prepare(
                    "INSERT INTO hugo_blob_cache (input_id, path, blob_sha, item_json, updated_at) \
                     VALUES (?, ?, ?, ?, ?) \
                     ON CONFLICT(input_id, path) DO UPDATE SET \
                       blob_sha = excluded.blob_sha, \
                       item_json = excluded.item_json, \
                       updated_at = excluded.updated_at",
                )
                .bind(&[
                    input_id.into(),
                    blob.path.into(),
                    blob.sha.into(),
                    js_opt_str(item_json.as_deref()),
                    now.clone().into(),
                ])?,
            );
        }
    }

    if !tree.truncated {
        for cached_path in cache.keys() {
            if !live_paths.contains(cached_path) {
                cache_writes.push(
                    db.prepare("DELETE FROM hugo_blob_cache WHERE input_id = ? AND path = ?")
                        .bind(&[input_id.into(), cached_path.as_str().into()])?,
                );
            }
        }
    }

    while !cache_writes.is_empty() {
        let end = cache_writes.len().min(50);
        let chunk: Vec<D1PreparedStatement> = cache_writes.drain(..end).collect();
        db.batch(chunk).await?;
    }

    items.sort_by(|a, b| {
        let a_key = a
            .event_date
            .as_deref()
            .or(a.published_at.as_deref())
            .unwrap_or("");
        let b_key = b
            .event_date
            .as_deref()
            .or(b.published_at.as_deref())
            .unwrap_or("");
        b_key.cmp(a_key).then_with(|| a.title.cmp(&b.title))
    });

    Ok(items)
}

fn resolve_api_base(provider: GitProvider, custom: Option<&str>) -> String {
    if let Some(base) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        return base.trim_end_matches('/').to_string();
    }
    match provider {
        GitProvider::Github => "https://api.github.com".to_string(),
        GitProvider::Forgejo => "https://git.example.com".to_string(),
    }
}

async fn get_json<T: serde::de::DeserializeOwned>(
    url: &str,
    provider: GitProvider,
    token: Option<&str>,
) -> Result<T> {
    let headers = Headers::new();
    headers.set("User-Agent", "gossipgirl/0.1")?;
    headers.set("Accept", "application/json")?;
    if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) {
        let auth = match provider {
            GitProvider::Github => format!("Bearer {tok}"),
            GitProvider::Forgejo => format!("token {tok}"),
        };
        headers.set("Authorization", &auth)?;
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Get).with_headers(headers);
    let req = Request::new_with_init(url, &init)?;
    let mut resp = Fetch::Request(req).send().await?;
    let status = resp.status_code();
    if status >= 400 {
        if status == 403 || status == 429 {
            let remaining = resp.headers().get("x-ratelimit-remaining").ok().flatten();
            let retry_after = resp.headers().get("retry-after").ok().flatten();
            let is_rate_limited = status == 429
                || remaining.as_deref().map(str::trim) == Some("0")
                || retry_after.is_some();
            if is_rate_limited {
                let provider_name = match provider {
                    GitProvider::Github => "GitHub",
                    GitProvider::Forgejo => "Forgejo",
                };
                let retry_hint = retry_after
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!(" (retry after {s}s)"))
                    .unwrap_or_default();
                let token_hint = if token.map(str::trim).is_some_and(|s| !s.is_empty()) {
                    "Wait for the rate limit window to reset or verify your personal access token quota."
                } else {
                    "Add a personal access token in the feed settings to increase the rate limit."
                };
                return Err(Error::from(format!(
                    "{provider_name} API rate limit exceeded (HTTP {status}){retry_hint}. {token_hint}"
                )));
            }
        }
        return Err(Error::from(format!(
            "Git API returned HTTP {status} for {url}"
        )));
    }
    resp.json().await
}

fn split_dir_file(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, file)) => (dir, file),
        None => ("", path),
    }
}

fn is_leaf_bundle_index(filename: &str) -> bool {
    filename.eq_ignore_ascii_case("index.md") || filename.eq_ignore_ascii_case("index.markdown")
}

fn select_candidate_blobs(entries: Vec<GitTreeEntry>, cfg: &HugoGitConfig) -> Vec<MatchedBlob> {
    let matched: Vec<MatchedBlob> = entries
        .into_iter()
        .filter(|e| e.entry_type == "blob")
        .filter_map(|e| {
            let content_prefix = path_matches(&e.path, cfg)?;
            Some(MatchedBlob {
                path: e.path,
                sha: e.sha,
                content_prefix,
            })
        })
        .collect();

    // If a directory contains a leaf bundle index (`index.md` or `index.markdown`),
    // ignore sibling `.md`/`.markdown` resource files in that same directory.
    let leaf_bundle_dirs: HashSet<String> = matched
        .iter()
        .filter_map(|b| {
            let (dir, file) = split_dir_file(&b.path);
            is_leaf_bundle_index(file).then(|| dir.to_string())
        })
        .collect();

    matched
        .into_iter()
        .filter(|b| {
            let (dir, file) = split_dir_file(&b.path);
            !leaf_bundle_dirs.contains(dir) || is_leaf_bundle_index(file)
        })
        .collect()
}

fn path_matches(path: &str, cfg: &HugoGitConfig) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
        return None;
    }
    // Skip section index pages.
    if lower == "_index.md"
        || lower.ends_with("/_index.md")
        || lower == "_index.markdown"
        || lower.ends_with("/_index.markdown")
    {
        return None;
    }

    let matched_prefix: Option<String> = if cfg.content_paths.is_empty() {
        path.starts_with("content/").then(|| "content/".to_string())
    } else {
        cfg.content_paths.iter().find_map(|prefix| {
            let clean = prefix.trim().trim_matches('/');
            if clean.is_empty() {
                Some(String::new())
            } else {
                let with_slash = format!("{clean}/");
                path.starts_with(&with_slash).then_some(with_slash)
            }
        })
    };
    let prefix = matched_prefix?;

    if cfg.include_sections.is_empty() {
        return Some(prefix);
    }

    let rel = if prefix.is_empty() {
        path
    } else {
        path.strip_prefix(&prefix).unwrap_or(path)
    };
    let section = rel.split('/').next().unwrap_or("");
    let matches_section = cfg
        .include_sections
        .iter()
        .any(|s| s.trim().trim_matches('/').eq_ignore_ascii_case(section));
    matches_section.then_some(prefix)
}

#[derive(Default)]
struct Frontmatter {
    title: Option<String>,
    date: Option<String>,
    event_date: Option<String>,
    draft: bool,
    summary: Option<String>,
    description: Option<String>,
    tags: Vec<String>,
    url: Option<String>,
    slug: Option<String>,
    images: Vec<String>,
}

/// Parse a Hugo Markdown document containing YAML (`---`) or TOML (`+++`)
/// frontmatter using the default `"content/"` prefix.
/// Returns `None` for drafts or documents without a title.
#[cfg(test)]
fn parse_hugo_document(raw: &str, rel_path: &str, site_base_url: &str) -> Option<ContentItem> {
    parse_hugo_document_with_prefix(raw, rel_path, "content/", site_base_url)
}

/// Parse a Hugo Markdown document containing YAML (`---`) or TOML (`+++`)
/// frontmatter, stripping `content_prefix` when constructing the content URL.
/// Returns `None` for drafts or documents without a title.
pub fn parse_hugo_document_with_prefix(
    raw: &str,
    rel_path: &str,
    content_prefix: &str,
    site_base_url: &str,
) -> Option<ContentItem> {
    let normalized = raw.replace("\r\n", "\n");
    let (fm, body) = if let Some(rest) = normalized.strip_prefix("---\n") {
        let end = find_closing_delimiter(rest, "---")?;
        let yaml_src = &rest[..end];
        let body = rest[end..].lines().skip(1).collect::<Vec<_>>().join("\n");
        let parsed = parse_yaml_frontmatter(yaml_src)?;
        (parsed, body)
    } else {
        let rest = normalized.strip_prefix("+++\n")?;
        let end = find_closing_delimiter(rest, "+++")?;
        let toml_src = &rest[..end];
        let body = rest[end..].lines().skip(1).collect::<Vec<_>>().join("\n");
        let parsed = parse_toml_frontmatter(toml_src)?;
        (parsed, body)
    };

    if fm.draft {
        return None;
    }
    let title = fm.title?.trim().to_string();
    if title.is_empty() {
        return None;
    }

    let published_at = fm.date.as_deref().and_then(normalize_date_prefix);
    let event_date = fm.event_date.as_deref().and_then(normalize_date_prefix);
    let summary = fm
        .summary
        .or(fm.description)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| excerpt_from_body(&body, 220));
    let url = build_content_url(
        site_base_url,
        rel_path,
        content_prefix,
        fm.url.as_deref(),
        fm.slug.as_deref(),
    );

    let mut media_urls = Vec::new();
    for raw_img in &fm.images {
        if let Some(resolved) = resolve_media_url(raw_img, &url, site_base_url) {
            if !media_urls.contains(&resolved) {
                media_urls.push(resolved);
            }
        }
    }

    Some(ContentItem {
        item_key: rel_path.to_string(),
        title,
        url,
        published_at,
        event_date,
        summary,
        tags: fm.tags,
        media_urls,
    })
}

fn resolve_media_url(raw: &str, post_url: &str, site_base_url: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return Some(trimmed.to_string());
    }
    let base = site_base_url.trim().trim_end_matches('/');
    if trimmed.starts_with('/') {
        if base.is_empty() {
            return Some(trimmed.to_string());
        }
        return Some(format!("{base}{trimmed}"));
    }
    let rel = trimmed.trim_start_matches("./");
    if !base.is_empty() || post_url.starts_with("https://") || post_url.starts_with("http://") {
        let post_base = post_url.trim_end_matches('/');
        return Some(format!("{post_base}/{rel}"));
    }
    Some(trimmed.to_string())
}

fn find_closing_delimiter(after_open: &str, delim: &str) -> Option<usize> {
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        if line.trim() == delim {
            return Some(offset);
        }
        offset += line.len();
    }
    if after_open.ends_with(delim) {
        Some(after_open.len() - delim.len())
    } else {
        None
    }
}

fn parse_yaml_frontmatter(src: &str) -> Option<Frontmatter> {
    let value: serde_yaml::Value = serde_yaml::from_str(src).ok()?;
    let map = value.as_mapping()?;
    let get = |keys: &[&str]| -> Option<&serde_yaml::Value> {
        for k in keys {
            if let Some(v) = map.get(serde_yaml::Value::String((*k).to_string())) {
                return Some(v);
            }
        }
        None
    };
    let get_str = |keys: &[&str]| -> Option<String> {
        match get(keys)? {
            serde_yaml::Value::String(s) => Some(s.clone()),
            serde_yaml::Value::Number(n) => Some(n.to_string()),
            serde_yaml::Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    };
    let draft = matches!(get(&["draft"]), Some(serde_yaml::Value::Bool(true)));
    let tags = match get(&["tags"]) {
        Some(serde_yaml::Value::Sequence(seq)) => seq
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(serde_yaml::Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };

    let mut images = Vec::new();
    match get(&["images"]) {
        Some(serde_yaml::Value::Sequence(seq)) => {
            for v in seq {
                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    images.push(s.to_string());
                }
            }
        }
        Some(serde_yaml::Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                images.push(trimmed.to_string());
            }
        }
        _ => {}
    }
    if let Some(img) = get_str(&["image"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        images.push(img);
    }
    match get(&["cover"]) {
        Some(serde_yaml::Value::Mapping(cover_map)) => {
            if let Some(serde_yaml::Value::String(s)) =
                cover_map.get(serde_yaml::Value::String("image".to_string()))
            {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    images.push(trimmed.to_string());
                }
            }
        }
        Some(serde_yaml::Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                images.push(trimmed.to_string());
            }
        }
        _ => {}
    }

    Some(Frontmatter {
        title: get_str(&["title"]),
        date: get_str(&["date", "publishDate", "publishdate"]),
        event_date: get_str(&["event_date", "start_date", "eventDate", "startDate"]),
        draft,
        summary: get_str(&["summary"]),
        description: get_str(&["description"]),
        tags,
        url: get_str(&["url"]),
        slug: get_str(&["slug"]),
        images,
    })
}

fn parse_toml_frontmatter(src: &str) -> Option<Frontmatter> {
    let value: toml::Value = toml::from_str(src).ok()?;
    let table = value.as_table()?;
    let get = |keys: &[&str]| -> Option<&toml::Value> {
        for k in keys {
            if let Some(v) = table.get(*k) {
                return Some(v);
            }
        }
        None
    };
    let get_str = |keys: &[&str]| -> Option<String> {
        match get(keys)? {
            toml::Value::String(s) => Some(s.clone()),
            toml::Value::Datetime(dt) => Some(dt.to_string()),
            toml::Value::Integer(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let draft = matches!(get(&["draft"]), Some(toml::Value::Boolean(true)));
    let tags = match get(&["tags"]) {
        Some(toml::Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(toml::Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };

    let mut images = Vec::new();
    match get(&["images"]) {
        Some(toml::Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    images.push(s.to_string());
                }
            }
        }
        Some(toml::Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                images.push(trimmed.to_string());
            }
        }
        _ => {}
    }
    if let Some(img) = get_str(&["image"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        images.push(img);
    }
    match get(&["cover"]) {
        Some(toml::Value::Table(cover_tbl)) => {
            if let Some(toml::Value::String(s)) = cover_tbl.get("image") {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    images.push(trimmed.to_string());
                }
            }
        }
        Some(toml::Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                images.push(trimmed.to_string());
            }
        }
        _ => {}
    }

    Some(Frontmatter {
        title: get_str(&["title"]),
        date: get_str(&["date", "publishDate", "publishdate"]),
        event_date: get_str(&["event_date", "start_date", "eventDate", "startDate"]),
        draft,
        summary: get_str(&["summary"]),
        description: get_str(&["description"]),
        tags,
        url: get_str(&["url"]),
        slug: get_str(&["slug"]),
        images,
    })
}

fn excerpt_from_body(body: &str, max_chars: usize) -> String {
    let mut parts = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !parts.is_empty() {
                break;
            }
            continue;
        }
        if trimmed.starts_with('#') || trimmed.starts_with("{{") {
            continue;
        }
        parts.push(trimmed);
    }
    let joined = parts.join(" ");
    let mut chars = joined.chars();
    let snippet: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", snippet.trim_end())
    } else {
        snippet
    }
}

fn build_content_url(
    site_base_url: &str,
    rel_path: &str,
    content_prefix: &str,
    frontmatter_url: Option<&str>,
    slug: Option<&str>,
) -> String {
    let base = site_base_url.trim_end_matches('/');
    if let Some(fm_url) = frontmatter_url.map(str::trim).filter(|s| !s.is_empty()) {
        if fm_url.starts_with("https://") || fm_url.starts_with("http://") {
            return fm_url.to_string();
        }
        let path = if fm_url.starts_with('/') {
            fm_url.to_string()
        } else {
            format!("/{fm_url}")
        };
        return format!("{base}{path}");
    }

    let stripped = if content_prefix.is_empty() {
        rel_path
    } else {
        let prefix_clean = content_prefix.trim().trim_matches('/');
        if prefix_clean.is_empty() {
            rel_path
        } else {
            let with_slash = format!("{prefix_clean}/");
            rel_path.strip_prefix(&with_slash).unwrap_or(rel_path)
        }
    }
    .trim_matches('/');
    let without_ext = stripped
        .strip_suffix(".markdown")
        .or_else(|| stripped.strip_suffix(".md"))
        .unwrap_or(stripped);
    let mut segments: Vec<&str> = without_ext.split('/').filter(|s| !s.is_empty()).collect();
    if matches!(segments.last(), Some(&"index") | Some(&"_index")) {
        segments.pop();
    }
    if let Some(custom_slug) = slug.map(str::trim).filter(|s| !s.is_empty()) {
        if !segments.is_empty() {
            segments.pop();
        }
        segments.push(custom_slug.trim_matches('/'));
    }
    if segments.is_empty() {
        format!("{base}/")
    } else {
        format!("{base}/{}/", segments.join("/"))
    }
}

/// Normalize an ISO/Hugo date string to `YYYY-MM-DD`.
pub fn normalize_date_prefix(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 10 {
        return None;
    }
    let prefix = &trimmed[..10];
    if parse_ymd(prefix).is_some() {
        Some(prefix.to_string())
    } else {
        None
    }
}

/// Parse `YYYY-MM-DD` into `(year, month, day)`.
pub fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let bytes = s.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y: i32 = s[0..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// Convert a civil date to days since 1970-01-01 (Howard Hinnant algorithm).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = m as i64 + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Filter content items according to digest window mode.
pub fn filter_items(
    items: Vec<ContentItem>,
    window_mode: &str,
    since_iso: Option<&str>,
    upcoming_days: i64,
    now_ymd: &str,
) -> Vec<ContentItem> {
    let since_ymd = since_iso.and_then(normalize_date_prefix);
    let now_days = parse_ymd(now_ymd).map(|(y, m, d)| days_from_civil(y, m, d));

    items
        .into_iter()
        .filter(|item| match window_mode {
            "upcoming_days" => {
                let Some(now_d) = now_days else {
                    return false;
                };
                let target = item
                    .event_date
                    .as_deref()
                    .or(item.published_at.as_deref())
                    .and_then(parse_ymd);
                let Some((y, m, d)) = target else {
                    return false;
                };
                let item_d = days_from_civil(y, m, d);
                item_d >= now_d && item_d <= now_d + upcoming_days.max(0)
            }
            _ => match (since_ymd.as_deref(), item.published_at.as_deref()) {
                (None, None) => true,
                (None, Some(pub_d)) => pub_d <= now_ymd,
                // Use >= so posts published later the same day are not dropped;
                // digest_sent_items deduplicates items already sent on that day.
                // Enforce <= now_ymd so future-dated/scheduled posts are not included early.
                (Some(since), Some(pub_d)) => pub_d >= since && pub_d <= now_ymd,
                (Some(_), None) => false,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cfg() -> HugoGitConfig {
        HugoGitConfig {
            provider: GitProvider::Github,
            api_base: None,
            repo: "org/site".to_string(),
            branch: "main".to_string(),
            content_paths: vec!["site/content".to_string()],
            include_sections: vec!["posts".to_string()],
            site_base_url: "https://example.com".to_string(),
        }
    }

    #[test]
    fn parses_yaml_frontmatter_and_builds_hugo_url() {
        let doc = r#"---
title: Autumn Release Notes
date: 2026-10-12T08:00:00Z
summary: Everything new in this release.
tags:
  - release
  - news
---

First paragraph body text.
"#;
        let item = parse_hugo_document(
            doc,
            "content/posts/autumn-release/index.md",
            "https://blog.example.com/",
        )
        .unwrap();
        assert_eq!(item.title, "Autumn Release Notes");
        assert_eq!(item.published_at.as_deref(), Some("2026-10-12"));
        assert_eq!(item.summary, "Everything new in this release.");
        assert_eq!(item.tags, vec!["release", "news"]);
        assert_eq!(item.url, "https://blog.example.com/posts/autumn-release/");
    }

    #[test]
    fn parses_toml_frontmatter_with_event_date_and_fallback_summary() {
        let doc = r#"+++
title = "Community Meetup"
date = 2026-10-01
start_date = 2026-11-05T18:30:00Z
draft = false
tags = ["events", "local"]
+++

# Heading

Join us downtown for talks and coffee.
"#;
        let item = parse_hugo_document(
            doc,
            "content/events/community-meetup.md",
            "https://events.example.com",
        )
        .unwrap();
        assert_eq!(item.title, "Community Meetup");
        assert_eq!(item.published_at.as_deref(), Some("2026-10-01"));
        assert_eq!(item.event_date.as_deref(), Some("2026-11-05"));
        assert_eq!(item.summary, "Join us downtown for talks and coffee.");
        assert_eq!(
            item.url,
            "https://events.example.com/events/community-meetup/"
        );
    }

    #[test]
    fn skips_draft_documents_in_yaml_and_toml() {
        let yaml = "---\ntitle: Secret Draft\ndraft: true\ndate: 2026-10-10\n---\nBody\n";
        let toml = "+++\ntitle = \"Secret Draft\"\ndraft = true\ndate = 2026-10-10\n+++\nBody\n";
        assert!(parse_hugo_document(yaml, "content/posts/a.md", "https://example.com").is_none());
        assert!(parse_hugo_document(toml, "content/posts/b.md", "https://example.com").is_none());
    }

    #[test]
    fn filters_published_since_last_run_and_upcoming_days() {
        let items = vec![
            ContentItem {
                item_key: "old".to_string(),
                title: "Old Post".to_string(),
                url: "https://example.com/old".to_string(),
                published_at: Some("2026-10-01".to_string()),
                event_date: None,
                summary: "".to_string(),
                tags: vec![],
                media_urls: vec![],
            },
            ContentItem {
                item_key: "new".to_string(),
                title: "New Post".to_string(),
                url: "https://example.com/new".to_string(),
                published_at: Some("2026-10-15".to_string()),
                event_date: None,
                summary: "".to_string(),
                tags: vec![],
                media_urls: vec![],
            },
            ContentItem {
                item_key: "future".to_string(),
                title: "Scheduled Post".to_string(),
                url: "https://example.com/future".to_string(),
                published_at: Some("2026-10-25".to_string()),
                event_date: None,
                summary: "".to_string(),
                tags: vec![],
                media_urls: vec![],
            },
            ContentItem {
                item_key: "event-soon".to_string(),
                title: "Soon Event".to_string(),
                url: "https://example.com/soon".to_string(),
                published_at: Some("2026-09-01".to_string()),
                event_date: Some("2026-10-20".to_string()),
                summary: "".to_string(),
                tags: vec![],
                media_urls: vec![],
            },
            ContentItem {
                item_key: "event-far".to_string(),
                title: "Far Event".to_string(),
                url: "https://example.com/far".to_string(),
                published_at: Some("2026-09-01".to_string()),
                event_date: Some("2026-12-01".to_string()),
                summary: "".to_string(),
                tags: vec![],
                media_urls: vec![],
            },
        ];

        let recent = filter_items(
            items.clone(),
            "published_since_last_run",
            Some("2026-10-10T00:00:00Z"),
            7,
            "2026-10-16",
        );
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].item_key, "new");

        // Same-day posts are included (digest_sent_items prevents duplicates),
        // while future-dated posts are excluded.
        let same_day = filter_items(
            items.clone(),
            "published_since_last_run",
            Some("2026-10-15T08:00:00Z"),
            7,
            "2026-10-16",
        );
        assert_eq!(same_day.len(), 1);
        assert_eq!(same_day[0].item_key, "new");

        // First run (no since_iso) also excludes future-dated posts.
        let first_run = filter_items(
            items.clone(),
            "published_since_last_run",
            None,
            7,
            "2026-10-16",
        );
        assert!(!first_run.iter().any(|i| i.item_key == "future"));
        assert!(first_run.iter().any(|i| i.item_key == "new"));
        assert!(first_run.iter().any(|i| i.item_key == "old"));

        let upcoming = filter_items(items, "upcoming_days", None, 7, "2026-10-16");
        assert_eq!(upcoming.len(), 1);
        assert_eq!(upcoming[0].item_key, "event-soon");
    }

    #[test]
    fn path_matches_returns_prefix_and_excludes_section_indexes() {
        let cfg = sample_cfg();
        assert_eq!(
            path_matches("site/content/posts/hello.md", &cfg).as_deref(),
            Some("site/content/")
        );
        assert_eq!(path_matches("site/content/notes/hello.md", &cfg), None);
        assert_eq!(path_matches("site/content/posts/_index.md", &cfg), None);
        assert_eq!(
            path_matches("site/content/posts/_index.markdown", &cfg),
            None
        );
        assert_eq!(path_matches("_index.markdown", &cfg), None);
    }

    #[test]
    fn custom_content_paths_prefix_is_stripped_in_content_url() {
        let cfg = sample_cfg();
        let path = "site/content/posts/custom-prefix/index.md";
        let prefix = path_matches(path, &cfg).expect("path should match");
        assert_eq!(prefix, "site/content/");

        let doc = "---\ntitle: Custom Prefix Post\ndate: 2026-10-12\n---\nHello world.\n";
        let item = parse_hugo_document_with_prefix(doc, path, &prefix, &cfg.site_base_url).unwrap();
        assert_eq!(item.url, "https://example.com/posts/custom-prefix/");
    }

    #[test]
    fn leaf_bundle_skips_sibling_markdown_files() {
        let cfg = HugoGitConfig {
            content_paths: vec!["content".to_string()],
            include_sections: vec![],
            ..sample_cfg()
        };
        let entries = vec![
            GitTreeEntry {
                path: "content/posts/bundle-a/index.md".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha1".to_string(),
            },
            GitTreeEntry {
                path: "content/posts/bundle-a/notes.md".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha2".to_string(),
            },
            GitTreeEntry {
                path: "content/posts/bundle-a/extra.markdown".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha3".to_string(),
            },
            GitTreeEntry {
                path: "content/posts/bundle-b/index.markdown".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha4".to_string(),
            },
            GitTreeEntry {
                path: "content/posts/bundle-b/resource.md".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha5".to_string(),
            },
            GitTreeEntry {
                path: "content/posts/standalone.md".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha6".to_string(),
            },
            GitTreeEntry {
                path: "content/posts/_index.markdown".to_string(),
                entry_type: "blob".to_string(),
                sha: "sha7".to_string(),
            },
        ];

        let selected = select_candidate_blobs(entries, &cfg);
        let paths: Vec<&str> = selected.iter().map(|b| b.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "content/posts/bundle-a/index.md",
                "content/posts/bundle-b/index.markdown",
                "content/posts/standalone.md",
            ]
        );
    }

    #[test]
    fn extracts_and_resolves_frontmatter_images_yaml_and_toml() {
        let yaml_doc = r#"---
title: Photo Essay
date: 2026-10-12
images:
  - ./hero.jpg
  - /static/banner.png
  - https://cdn.example.com/full.webp
image: featured.png
cover:
  image: ./hero.jpg
---
Body text.
"#;
        let item = parse_hugo_document(
            yaml_doc,
            "content/posts/photo-essay/index.md",
            "https://blog.example.com/",
        )
        .unwrap();
        assert_eq!(
            item.media_urls,
            vec![
                "https://blog.example.com/posts/photo-essay/hero.jpg",
                "https://blog.example.com/static/banner.png",
                "https://cdn.example.com/full.webp",
                "https://blog.example.com/posts/photo-essay/featured.png",
            ]
        );

        let toml_doc = r#"+++
title = "TOML Cover"
date = 2026-10-12
cover = "/images/cover.jpg"

[extra]
unused = true
+++
Body text.
"#;
        let toml_item = parse_hugo_document(
            toml_doc,
            "content/posts/toml-cover.md",
            "https://blog.example.com",
        )
        .unwrap();
        assert_eq!(
            toml_item.media_urls,
            vec!["https://blog.example.com/images/cover.jpg"]
        );

        let toml_table_cover = r#"+++
title = "TOML Table Cover"
date = 2026-10-12

[cover]
image = "thumb.png"
+++
Body text.
"#;
        let toml_table_item = parse_hugo_document(
            toml_table_cover,
            "content/posts/table-cover/index.md",
            "https://blog.example.com",
        )
        .unwrap();
        assert_eq!(
            toml_table_item.media_urls,
            vec!["https://blog.example.com/posts/table-cover/thumb.png"]
        );
    }

    #[test]
    fn validates_hugo_git_config() {
        assert!(validate_config(&sample_cfg()).is_ok());

        // Empty site_base_url and None api_base are valid.
        let mut cfg = sample_cfg();
        cfg.site_base_url = "".to_string();
        cfg.api_base = Some("   ".to_string());
        assert!(validate_config(&cfg).is_ok());

        // Valid http:// and https:// api_base.
        let mut cfg = sample_cfg();
        cfg.api_base = Some("https://git.example.com".to_string());
        assert!(validate_config(&cfg).is_ok());

        // Invalid repo formats.
        for bad_repo in ["", "onlyowner", "owner/", "/name", "a/b/c", "own er/name"] {
            let mut cfg = sample_cfg();
            cfg.repo = bad_repo.to_string();
            assert!(
                validate_config(&cfg).is_err(),
                "expected error for repo '{bad_repo}'"
            );
        }

        // Empty branch.
        let mut cfg = sample_cfg();
        cfg.branch = "   ".to_string();
        assert!(validate_config(&cfg).is_err());

        // Invalid api_base scheme.
        let mut cfg = sample_cfg();
        cfg.api_base = Some("ftp://git.example.com".to_string());
        assert!(validate_config(&cfg).is_err());

        // Invalid site_base_url scheme.
        let mut cfg = sample_cfg();
        cfg.site_base_url = "example.com".to_string();
        assert!(validate_config(&cfg).is_err());
    }
}

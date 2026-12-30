//! Hugo Git repository content input (GitHub and Forgejo REST APIs).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Deserialize;
use worker::*;

use crate::types::{ContentItem, GitProvider, HugoGitConfig};

#[derive(Deserialize)]
struct GitTreeResponse {
    tree: Vec<GitTreeEntry>,
}

#[derive(Deserialize)]
struct GitTreeEntry {
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
}

#[derive(Deserialize)]
struct GitContentResponse {
    content: Option<String>,
    encoding: Option<String>,
}

/// Fetch and parse Markdown content items from a GitHub or Forgejo Hugo repo.
pub async fn fetch_items(cfg: &HugoGitConfig, token: Option<&str>) -> Result<Vec<ContentItem>> {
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
    let mut candidate_paths: Vec<String> = tree
        .tree
        .into_iter()
        .filter(|e| e.entry_type == "blob" && path_matches(&e.path, cfg))
        .map(|e| e.path)
        .collect();
    // Reverse-sort paths so date-prefixed posts (e.g. 2026/...) are fetched first
    // and cap at 45 to stay within Cloudflare Workers' 50-subrequest budget.
    candidate_paths.sort_by(|a, b| b.cmp(a));
    candidate_paths.truncate(45);

    let mut items = Vec::new();
    for path in candidate_paths {
        let encoded_path = path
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
                console_log!("hugo_git: failed to fetch {path}: {e}");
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
        if let Some(item) = parse_hugo_document(&markdown, &path, &cfg.site_base_url) {
            items.push(item);
        }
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
        return Err(Error::from(format!(
            "Git API returned HTTP {status} for {url}"
        )));
    }
    resp.json().await
}

fn path_matches(path: &str, cfg: &HugoGitConfig) -> bool {
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
        return false;
    }
    // Skip section index pages unless explicitly requested.
    if lower.ends_with("/_index.md") || lower == "_index.md" {
        return false;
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
    let Some(prefix) = matched_prefix else {
        return false;
    };

    if cfg.include_sections.is_empty() {
        return true;
    }

    let rel = if prefix.is_empty() {
        path
    } else {
        path.strip_prefix(&prefix).unwrap_or(path)
    };
    let section = rel.split('/').next().unwrap_or("");
    cfg.include_sections
        .iter()
        .any(|s| s.trim().trim_matches('/').eq_ignore_ascii_case(section))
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
}

/// Parse a Hugo Markdown document containing YAML (`---`) or TOML (`+++`)
/// frontmatter. Returns `None` for drafts or documents without a title.
pub fn parse_hugo_document(raw: &str, rel_path: &str, site_base_url: &str) -> Option<ContentItem> {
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
        fm.url.as_deref(),
        fm.slug.as_deref(),
    );

    Some(ContentItem {
        item_key: rel_path.to_string(),
        title,
        url,
        published_at,
        event_date,
        summary,
        tags: fm.tags,
        media_urls: Vec::new(),
    })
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

    let stripped = rel_path
        .strip_prefix("content/")
        .unwrap_or(rel_path)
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
                (None, _) => true,
                // Use >= so posts published later the same day are not dropped;
                // digest_sent_items deduplicates items already sent on that day.
                (Some(since), Some(pub_d)) => pub_d >= since,
                (Some(_), None) => false,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

        // Same-day posts are included (digest_sent_items prevents duplicates).
        let same_day = filter_items(
            items.clone(),
            "published_since_last_run",
            Some("2026-10-15T08:00:00Z"),
            7,
            "2026-10-16",
        );
        assert_eq!(same_day.len(), 1);
        assert_eq!(same_day[0].item_key, "new");

        let upcoming = filter_items(items, "upcoming_days", None, 7, "2026-10-16");
        assert_eq!(upcoming.len(), 1);
        assert_eq!(upcoming[0].item_key, "event-soon");
    }

    #[test]
    fn path_matches_strips_custom_content_prefix_for_include_sections() {
        let cfg = HugoGitConfig {
            provider: GitProvider::Github,
            api_base: None,
            repo: "org/site".to_string(),
            branch: "main".to_string(),
            content_paths: vec!["site/content".to_string()],
            include_sections: vec!["posts".to_string()],
            site_base_url: "https://example.com".to_string(),
        };
        assert!(path_matches("site/content/posts/hello.md", &cfg));
        assert!(!path_matches("site/content/notes/hello.md", &cfg));
        assert!(!path_matches("site/content/posts/_index.md", &cfg));
    }
}

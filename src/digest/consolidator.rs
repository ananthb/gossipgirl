//! Digest consolidator: fetch inputs, deduplicate, skip empty runs, draft via
//! Workers AI (with deterministic Markdown fallback), and optionally auto-send.

use serde::Serialize;
use worker::*;

use crate::crypto::decrypt_secret;
use crate::db::{
    js_i64, js_opt_str, output_ids, row_bool, row_i64, row_opt_str, row_str, target_statements,
};
use crate::helpers::{env_opt, generate_id, is_dev_mode, now_iso};
use crate::inputs::fetch_input_items;
use crate::inputs::hugo_git::filter_items;
use crate::queue::send::enqueue_issue_deliveries;
use crate::types::ContentItem;

pub const DEFAULT_AI_MODEL: &str = "@cf/meta/llama-4-scout-17b-16e-instruct";

pub const DIGEST_QUERY: &str = "
    SELECT d.*, (SELECT json_group_array(output_id)
                 FROM digest_outputs WHERE digest_id = d.id) AS output_ids_json
    FROM digests d";

/// Digest row fields required by the consolidator.
#[derive(Clone, Debug)]
pub struct DigestRecord {
    pub id: String,
    pub org_id: String,
    pub name: String,
    pub input_ids: Vec<String>,
    pub output_ids: Vec<String>,
    pub window_mode: String,
    pub upcoming_days: i64,
    pub use_ai: bool,
    pub system_prompt: String,
    pub approval_mode: String,
    pub subject_template: String,
    pub last_run_at: Option<String>,
    pub updated_at: String,
}

impl DigestRecord {
    pub fn from_row(row: &serde_json::Value) -> Result<Self> {
        Ok(Self {
            id: row_str(row, "id"),
            org_id: row_str(row, "org_id"),
            name: row_str(row, "name"),
            input_ids: serde_json::from_str(&row_str(row, "input_ids_json"))?,
            output_ids: output_ids(row)?,
            window_mode: row_str(row, "window_mode"),
            upcoming_days: row_i64(row, "upcoming_days"),
            use_ai: row_bool(row, "use_ai"),
            system_prompt: row_str(row, "system_prompt"),
            approval_mode: row_str(row, "approval_mode"),
            subject_template: row_str(row, "subject_template"),
            last_run_at: row_opt_str(row, "last_run_at"),
            updated_at: row_str(row, "updated_at"),
        })
    }
}

/// Result returned by [`run_digest`] (used by both scheduled runs and dry-run API).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestRunResult {
    pub skipped_empty: bool,
    pub item_count: usize,
    pub items: Vec<ContentItem>,
    pub subject: String,
    pub body_markdown: String,
    pub used_ai: bool,
    pub issue_id: Option<String>,
    pub status: String,
}

/// Render a digest subject template supporting `{{name}}`, `{{date}}`, and `{{count}}`.
pub fn render_subject(template: &str, name: &str, date_ymd: &str, count: usize) -> String {
    let tpl = if template.trim().is_empty() {
        "{{name}} — {{date}}"
    } else {
        template
    };
    tpl.replace("{{name}}", name)
        .replace("{{date}}", date_ymd)
        .replace("{{count}}", &count.to_string())
}

/// Build deterministic Markdown for a digest when AI drafting is disabled or unavailable.
pub fn render_deterministic_markdown(digest_name: &str, items: &[(String, ContentItem)]) -> String {
    let mut out = format!("# {digest_name}\n\n");
    for (input_name, item) in items {
        let date_label = item
            .event_date
            .as_deref()
            .or(item.published_at.as_deref())
            .map(|d| format!(" ({d})"))
            .unwrap_or_default();
        if item.url.trim().is_empty() {
            out.push_str(&format!("## {}{date_label}\n", item.title));
        } else {
            out.push_str(&format!("## [{}]({}){date_label}\n", item.title, item.url));
        }
        if let Some(img) = item.media_urls.first().filter(|u| !u.trim().is_empty()) {
            out.push_str(&format!("\n![{}]({img})\n", item.title));
        }
        if !item.summary.trim().is_empty() {
            out.push_str(&format!("\n{}\n", item.summary.trim()));
        }
        out.push_str(&format!("\n*Source: {input_name}*\n\n"));
    }
    out.trim_end().to_string()
}

#[derive(Serialize)]
struct AiMessage {
    role: String,
    content: String,
}

#[derive(Serialize)]
struct AiRequest {
    messages: Vec<AiMessage>,
    max_tokens: u32,
}

async fn draft_with_ai(
    env: &Env,
    digest: &DigestRecord,
    items: &[(String, ContentItem)],
) -> Result<String> {
    if is_dev_mode(env) {
        let bullets = items
            .iter()
            .map(|(src, it)| format!("- [{}]({}) — {} ({src})", it.title, it.url, it.summary))
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(format!(
            "# {}\n\nHere is your dev-mode AI digest summary:\n\n{bullets}",
            digest.name
        ));
    }

    let model = env_opt(env, "AI_MODEL").unwrap_or_else(|| DEFAULT_AI_MODEL.to_string());
    let ai = env.ai("AI")?;

    let system = if digest.system_prompt.trim().is_empty() {
        "You are a newsletter editor. Write a concise, warm Markdown digest summarizing only the items provided. Preserve every link verbatim and do not invent facts."
    } else {
        digest.system_prompt.trim()
    };

    let item_lines = items
        .iter()
        .map(|(src, it)| {
            let date = it
                .event_date
                .as_deref()
                .or(it.published_at.as_deref())
                .unwrap_or("undated");
            let tags_line = if it.tags.is_empty() {
                String::new()
            } else {
                format!("\n  Tags: {}", it.tags.join(", "))
            };
            format!(
                "- Source: {src}\n  Title: {}\n  Date: {date}\n  URL: {}{tags_line}\n  Summary: {}",
                it.title, it.url, it.summary
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");

    let req = AiRequest {
        messages: vec![
            AiMessage {
                role: "system".to_string(),
                content: system.to_string(),
            },
            AiMessage {
                role: "user".to_string(),
                content: format!(
                    "Compose the newsletter '{}' in Markdown using these items:\n\n{}",
                    digest.name, item_lines
                ),
            },
        ],
        max_tokens: 1200,
    };

    let resp: serde_json::Value = ai
        .run(&model, &req)
        .await
        .map_err(|e| Error::from(format!("Workers AI error: {e:?}")))?;

    let text = resp
        .as_str()
        .or_else(|| resp.get("response").and_then(|v| v.as_str()))
        .or_else(|| {
            resp.get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c0| c0.get("message"))
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
        })
        .or_else(|| resp.get("output_text").and_then(|v| v.as_str()))
        .or_else(|| {
            resp.get("result")
                .and_then(|r| r.get("response"))
                .and_then(|v| v.as_str())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::from("Workers AI returned an empty or unrecognized response"))?;

    Ok(text.to_string())
}

/// Run a digest consolidation (either live or `dry_run = true`).
pub async fn run_digest(
    env: &Env,
    db: &D1Database,
    digest: &DigestRecord,
    now_ymd: &str,
    started_at: &str,
    dry_run: bool,
) -> Result<DigestRunResult> {
    let mut collected: Vec<(String, String, ContentItem)> = Vec::new();

    for input_id in &digest.input_ids {
        let row = db
            .prepare("SELECT name, kind, account_id, config_json, secret_encrypted, enabled FROM inputs WHERE id = ?")
            .bind(&[input_id.clone().into()])?
            .first::<serde_json::Value>(None)
            .await?;
        let Some(row) = row else {
            continue;
        };
        if row.get("enabled").and_then(|v| v.as_i64()).unwrap_or(1) == 0 {
            continue;
        }
        let input_name = row_str(&row, "name");
        let kind = row_str(&row, "kind");
        let account_id = row_opt_str(&row, "account_id");
        let config_json = row_str(&row, "config_json");
        let secret = match row_opt_str(&row, "secret_encrypted") {
            Some(enc) => Some(decrypt_secret(env, &enc).await?),
            None => None,
        };

        let raw_items = fetch_input_items(
            env,
            db,
            input_id,
            &kind,
            account_id.as_deref(),
            &config_json,
            secret.as_deref(),
        )
        .await?;
        let filtered = filter_items(
            raw_items,
            &digest.window_mode,
            digest.last_run_at.as_deref(),
            digest.upcoming_days,
            now_ymd,
        );

        if filtered.is_empty() {
            continue;
        }

        let sent_rows = db
            .prepare("SELECT item_key FROM digest_sent_items WHERE digest_id = ? AND input_id = ?")
            .bind(&[digest.id.clone().into(), input_id.clone().into()])?
            .all()
            .await?
            .results::<serde_json::Value>()?;
        let sent_keys: std::collections::HashSet<String> =
            sent_rows.iter().map(|r| row_str(r, "item_key")).collect();

        for item in filtered {
            if !sent_keys.contains(&item.item_key) {
                collected.push((input_id.clone(), input_name.clone(), item));
            }
        }
    }

    if collected.is_empty() {
        if !dry_run {
            let finished = now_iso();
            record_digest_run(
                db,
                &digest.id,
                "skipped_empty",
                0,
                None,
                None,
                started_at,
                &finished,
            )
            .await?;
        }
        return Ok(DigestRunResult {
            skipped_empty: true,
            item_count: 0,
            items: Vec::new(),
            subject: render_subject(&digest.subject_template, &digest.name, now_ymd, 0),
            body_markdown: String::new(),
            used_ai: false,
            issue_id: None,
            status: "skipped_empty".to_string(),
        });
    }

    let pairs: Vec<(String, ContentItem)> = collected
        .iter()
        .map(|(_, name, item)| (name.clone(), item.clone()))
        .collect();
    let plain_items: Vec<ContentItem> = collected.iter().map(|(_, _, item)| item.clone()).collect();

    let (body_markdown, used_ai) = if digest.use_ai {
        match draft_with_ai(env, digest, &pairs).await {
            Ok(md) => (md, true),
            Err(e) => {
                console_log!("digest {}: AI failed, using fallback: {e}", digest.id);
                (render_deterministic_markdown(&digest.name, &pairs), false)
            }
        }
    } else {
        (render_deterministic_markdown(&digest.name, &pairs), false)
    };

    let subject = render_subject(
        &digest.subject_template,
        &digest.name,
        now_ymd,
        plain_items.len(),
    );

    if dry_run {
        return Ok(DigestRunResult {
            skipped_empty: false,
            item_count: plain_items.len(),
            items: plain_items,
            subject,
            body_markdown,
            used_ai,
            issue_id: None,
            status: "dry_run".to_string(),
        });
    }

    let now = now_iso();
    let issue_id = generate_id();
    // Claim the exact schedule revision before creating a campaign. A concurrent run,
    // edit or deletion must not send the stale version or consume its feed items.
    let claim = db
        .prepare(
            "UPDATE digests SET last_run_at = ?, updated_at = ?
         WHERE id = ? AND updated_at = ? AND enabled = 1",
        )
        .bind(&[
            now.clone().into(),
            now.clone().into(),
            digest.id.clone().into(),
            digest.updated_at.clone().into(),
        ])?;
    let issue = db.prepare(
        "INSERT INTO issues (id, org_id, output_id, digest_id, subject, body_markdown, created_at, updated_at)
         SELECT ?, ?, ?, ?, ?, ?, ?, ? WHERE changes() > 0",
    )
    .bind(&[
        issue_id.clone().into(),
        digest.org_id.clone().into(),
        digest.output_ids[0].clone().into(),
        digest.id.clone().into(),
        subject.clone().into(),
        body_markdown.clone().into(),
        now.clone().into(),
        now.clone().into(),
    ])?;
    let mut statements = vec![claim, issue];
    statements.extend(target_statements(
        db,
        "issue_outputs",
        &issue_id,
        &digest.output_ids,
    )?);
    for (input_id, _, item) in &collected {
        statements.push(
            db.prepare(
                "INSERT INTO digest_sent_items (digest_id, input_id, item_key, sent_at)
             SELECT ?, ?, ?, ? WHERE EXISTS (SELECT 1 FROM issues WHERE id = ?)
             ON CONFLICT(digest_id, input_id, item_key) DO NOTHING",
            )
            .bind(&[
                digest.id.clone().into(),
                input_id.clone().into(),
                item.item_key.clone().into(),
                now.clone().into(),
                issue_id.clone().into(),
            ])?,
        );
    }
    let results = db.batch(statements).await?;
    if results[0].meta()?.and_then(|meta| meta.changes) != Some(1) {
        return Err(Error::from("Digest changed before campaign creation"));
    }

    if digest.approval_mode == "auto_send" {
        let est = crate::api::billing::estimate_issue_deliveries(db, &issue_id).await?;
        if let Err((needed, available)) =
            crate::api::billing::check_org_can_publish(env, db, &digest.org_id, est).await?
        {
            let msg = format!("Insufficient credits: need {needed}, have {available}.");
            let finished = now_iso();
            record_digest_run(
                db,
                &digest.id,
                "failed",
                plain_items.len() as i64,
                Some(&issue_id),
                Some(&msg),
                started_at,
                &finished,
            )
            .await?;
            return Err(Error::from(msg));
        }
        let queued = enqueue_issue_deliveries(env, db, &issue_id, &now)
            .await
            .and_then(|count| {
                count.ok_or_else(|| Error::from("Campaign already claimed or changed"))
            });
        if let Err(e) = queued {
            let finished = now_iso();
            record_digest_run(
                db,
                &digest.id,
                "failed",
                plain_items.len() as i64,
                Some(&issue_id),
                Some(&e.to_string()),
                started_at,
                &finished,
            )
            .await?;
            return Err(e);
        }
    }

    let finished = now_iso();
    record_digest_run(
        db,
        &digest.id,
        "completed",
        plain_items.len() as i64,
        Some(&issue_id),
        None,
        started_at,
        &finished,
    )
    .await?;
    Ok(DigestRunResult {
        skipped_empty: false,
        item_count: plain_items.len(),
        items: plain_items,
        subject,
        body_markdown,
        used_ai,
        issue_id: Some(issue_id),
        status: "completed".to_string(),
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn record_digest_run(
    db: &D1Database,
    digest_id: &str,
    status: &str,
    items_found: i64,
    issue_id: Option<&str>,
    error: Option<&str>,
    started_at: &str,
    finished_at: &str,
) -> Result<()> {
    let run_id = generate_id();
    db.prepare(
        "INSERT INTO digest_runs (id, digest_id, status, items_found, issue_id, error, started_at, finished_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&[
        run_id.into(),
        digest_id.into(),
        status.into(),
        js_i64(items_found),
        js_opt_str(issue_id),
        js_opt_str(error),
        started_at.into(),
        finished_at.into(),
    ])?
    .run()
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_template_and_deterministic_markdown_render_cleanly() {
        assert_eq!(
            render_subject("{{name}} ({{count}}) - {{date}}", "Weekly", "2026-10-12", 3),
            "Weekly (3) - 2026-10-12"
        );
        let md = render_deterministic_markdown(
            "Weekly Notes",
            &[(
                "Blog".to_string(),
                ContentItem {
                    item_key: "a.md".to_string(),
                    title: "Release 1.0".to_string(),
                    url: "https://example.com/release/".to_string(),
                    published_at: Some("2026-10-10".to_string()),
                    event_date: None,
                    summary: "Initial launch.".to_string(),
                    tags: vec![],
                    media_urls: vec![],
                },
            )],
        );
        assert!(md.contains("# Weekly Notes"));
        assert!(md.contains("[Release 1.0](https://example.com/release/) (2026-10-10)"));
        assert!(md.contains("Initial launch."));
        assert!(md.contains("*Source: Blog*"));
    }
}

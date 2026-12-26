//! CRUD and dry-run consolidation for scheduled digests (`/api/digests`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{js_bool, js_i64, row_bool, row_i64, row_opt_str, row_str};
use crate::digest::consolidator::{run_digest, DigestRecord};
use crate::digest::scheduler::UtcTime;
use crate::helpers::{generate_id, json_error, json_response, now_iso};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DigestWriteBody {
    name: String,
    #[serde(default)]
    input_ids: Vec<String>,
    output_id: String,
    #[serde(default = "default_cron")]
    schedule_cron: String,
    #[serde(default = "default_window_mode")]
    window_mode: String,
    #[serde(default = "default_upcoming_days")]
    upcoming_days: i64,
    #[serde(default = "default_true")]
    use_ai: bool,
    #[serde(default)]
    system_prompt: String,
    #[serde(default = "default_approval_mode")]
    approval_mode: String,
    #[serde(default = "default_subject_template")]
    subject_template: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_cron() -> String {
    "0 9 * * 1".to_string()
}
fn default_window_mode() -> String {
    "published_since_last_run".to_string()
}
fn default_upcoming_days() -> i64 {
    7
}
fn default_approval_mode() -> String {
    "draft".to_string()
}
fn default_subject_template() -> String {
    "{{name}} — {{date}}".to_string()
}
fn default_true() -> bool {
    true
}

fn row_to_digest(row: &serde_json::Value) -> DigestRecord {
    let input_ids: Vec<String> =
        serde_json::from_str(&row_str(row, "input_ids_json")).unwrap_or_default();
    DigestRecord {
        id: row_str(row, "id"),
        name: row_str(row, "name"),
        input_ids,
        output_id: row_str(row, "output_id"),
        window_mode: row_str(row, "window_mode"),
        upcoming_days: row_i64(row, "upcoming_days"),
        use_ai: row_bool(row, "use_ai"),
        system_prompt: row_str(row, "system_prompt"),
        approval_mode: row_str(row, "approval_mode"),
        subject_template: row_str(row, "subject_template"),
        last_run_at: row_opt_str(row, "last_run_at"),
    }
}

async fn row_to_json(db: &D1Database, row: &serde_json::Value) -> Result<serde_json::Value> {
    let id = row_str(row, "id");
    let input_ids: Vec<String> =
        serde_json::from_str(&row_str(row, "input_ids_json")).unwrap_or_default();
    let last_run = db
        .prepare(
            "SELECT status, items_found, issue_id, error, started_at, finished_at \
             FROM digest_runs WHERE digest_id = ? ORDER BY started_at DESC LIMIT 1",
        )
        .bind(&[id.clone().into()])?
        .first::<serde_json::Value>(None)
        .await?;

    Ok(serde_json::json!({
        "id": id,
        "name": row_str(row, "name"),
        "inputIds": input_ids,
        "outputId": row_str(row, "output_id"),
        "scheduleCron": row_str(row, "schedule_cron"),
        "windowMode": row_str(row, "window_mode"),
        "upcomingDays": row_i64(row, "upcoming_days"),
        "useAi": row_bool(row, "use_ai"),
        "systemPrompt": row_str(row, "system_prompt"),
        "approvalMode": row_str(row, "approval_mode"),
        "subjectTemplate": row_str(row, "subject_template"),
        "enabled": row_bool(row, "enabled"),
        "lastRunAt": row_opt_str(row, "last_run_at"),
        "lastRun": last_run,
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    }))
}

pub async fn list(db: &D1Database, principal: &Principal) -> Result<Response> {
    let rows = db
        .prepare("SELECT * FROM digests ORDER BY name ASC")
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let mut digests = Vec::new();
    for row in &rows {
        let output_id = row_str(row, "output_id");
        if principal.can_draft_output(&output_id) {
            digests.push(row_to_json(db, row).await?);
        }
    }
    json_response(&serde_json::json!({ "digests": digests }), 200)
}

fn validate_digest_body(body: &DigestWriteBody) -> Option<&'static str> {
    if body.name.trim().is_empty() {
        return Some("Digest name is required.");
    }
    if body.schedule_cron.split_whitespace().count() != 5 {
        return Some("scheduleCron must be a 5-field UTC cron expression.");
    }
    if !matches!(
        body.window_mode.as_str(),
        "published_since_last_run" | "upcoming_days"
    ) {
        return Some("Invalid windowMode.");
    }
    if !matches!(body.approval_mode.as_str(), "draft" | "auto_send") {
        return Some("Invalid approvalMode.");
    }
    None
}

pub async fn create(mut req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let body: DigestWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid digest payload: {e}"), 400),
    };
    if let Some(msg) = validate_digest_body(&body) {
        return json_error("invalid_body", msg, 400);
    }
    if let Err(e) = principal.require_output_draft(&body.output_id) {
        return e.into_response();
    }
    for input_id in &body.input_ids {
        if let Err(e) = principal.require_input_read(input_id) {
            return e.into_response();
        }
    }

    let id = generate_id();
    let now = now_iso();
    let input_ids_json = serde_json::to_string(&body.input_ids)
        .map_err(|e| Error::from(format!("serialize input_ids: {e}")))?;

    db.prepare(
        "INSERT INTO digests (id, name, input_ids_json, output_id, schedule_cron, window_mode, upcoming_days, use_ai, system_prompt, approval_mode, subject_template, enabled, last_run_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?)",
    )
    .bind(&[
        id.clone().into(),
        body.name.trim().into(),
        input_ids_json.into(),
        body.output_id.into(),
        body.schedule_cron.trim().into(),
        body.window_mode.into(),
        js_i64(body.upcoming_days.max(1)),
        js_bool(body.use_ai),
        body.system_prompt.into(),
        body.approval_mode.into(),
        body.subject_template.into(),
        js_bool(body.enabled),
        now.clone().into(),
        now.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM digests WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Created digest not found"))?;
    json_response(&row_to_json(db, &row).await?, 201)
}

pub async fn update(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let existing = db
        .prepare("SELECT output_id FROM digests WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Digest not found.", 404);
    };
    if let Err(e) = principal.require_output_draft(&row_str(&existing, "output_id")) {
        return e.into_response();
    }

    let body: DigestWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid digest payload: {e}"), 400),
    };
    if let Some(msg) = validate_digest_body(&body) {
        return json_error("invalid_body", msg, 400);
    }
    if let Err(e) = principal.require_output_draft(&body.output_id) {
        return e.into_response();
    }
    for input_id in &body.input_ids {
        if let Err(e) = principal.require_input_read(input_id) {
            return e.into_response();
        }
    }

    let input_ids_json = serde_json::to_string(&body.input_ids)
        .map_err(|e| Error::from(format!("serialize input_ids: {e}")))?;
    let now = now_iso();

    db.prepare(
        "UPDATE digests SET name = ?, input_ids_json = ?, output_id = ?, schedule_cron = ?, window_mode = ?, upcoming_days = ?, use_ai = ?, system_prompt = ?, approval_mode = ?, subject_template = ?, enabled = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&[
        body.name.trim().into(),
        input_ids_json.into(),
        body.output_id.into(),
        body.schedule_cron.trim().into(),
        body.window_mode.into(),
        js_i64(body.upcoming_days.max(1)),
        js_bool(body.use_ai),
        body.system_prompt.into(),
        body.approval_mode.into(),
        body.subject_template.into(),
        js_bool(body.enabled),
        now.into(),
        id.into(),
    ])?
    .run()
    .await?;

    let row = db
        .prepare("SELECT * FROM digests WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Updated digest not found"))?;
    json_response(&row_to_json(db, &row).await?, 200)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let existing = db
        .prepare("SELECT output_id FROM digests WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Digest not found.", 404);
    };
    if let Err(e) = principal.require_output_draft(&row_str(&existing, "output_id")) {
        return e.into_response();
    }
    db.prepare("DELETE FROM digests WHERE id = ?")
        .bind(&[id.into()])?
        .run()
        .await?;
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn dry_run(
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let row = db
        .prepare("SELECT * FROM digests WHERE id = ?")
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(row) = row else {
        return json_error("not_found", "Digest not found.", 404);
    };
    let digest = row_to_digest(&row);
    if let Err(e) = principal.require_output_draft(&digest.output_id) {
        return e.into_response();
    }
    for input_id in &digest.input_ids {
        if let Err(e) = principal.require_input_read(input_id) {
            return e.into_response();
        }
    }

    let now_ymd = UtcTime::now().ymd();
    let started_at = now_iso();
    let result = run_digest(env, db, &digest, &now_ymd, &started_at, true).await?;
    json_response(&result, 200)
}

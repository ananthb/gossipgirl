//! CRUD and dry-run consolidation for scheduled digests (`/api/digests`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{
    count_query, js_bool, js_i64, lists_single_org, query_param, row_bool, row_i64, row_opt_str,
    row_str, target_statements, Destinations,
};
use crate::digest::consolidator::{run_digest, DigestRecord, DIGEST_QUERY};
use crate::digest::scheduler::UtcTime;
use crate::helpers::{generate_id, json_error, json_response, now_iso};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DigestWriteBody {
    name: String,
    #[serde(default)]
    input_ids: Vec<String>,
    #[serde(flatten)]
    destinations: Destinations,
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

fn require_access(
    principal: &Principal,
    org_id: &str,
    input_ids: &[String],
    output_ids: &[String],
    auto_send: bool,
) -> std::result::Result<(), crate::auth::rbac::RbacError> {
    for id in input_ids {
        principal.require_input_read(id, org_id)?;
    }
    for id in output_ids {
        if auto_send {
            principal.require_output_publish(id, org_id)?;
        } else {
            principal.require_output_draft(id, org_id)?;
        }
    }
    Ok(())
}

async fn load_digest(db: &D1Database, id: &str) -> Result<Option<serde_json::Value>> {
    db.prepare(format!("{DIGEST_QUERY} WHERE d.id = ?"))
        .bind(&[id.into()])?
        .first::<serde_json::Value>(None)
        .await
}

async fn row_to_json(db: &D1Database, row: &serde_json::Value) -> Result<serde_json::Value> {
    let id = row_str(row, "id");
    let digest = DigestRecord::from_row(row)?;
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
        "orgId": digest.org_id,
        "name": row_str(row, "name"),
        "inputIds": digest.input_ids,
        "outputId": digest.output_ids[0],
        "outputIds": digest.output_ids,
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

pub async fn list(req: &Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let org_filter = query_param(req, "orgId");
    let rows = db
        .prepare(format!("{DIGEST_QUERY} ORDER BY d.name ASC"))
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let mut digests = Vec::new();
    for row in &rows {
        let digest = DigestRecord::from_row(row)?;
        if org_filter.as_deref().is_some_and(|f| f != digest.org_id) {
            continue;
        }
        if require_access(
            principal,
            &digest.org_id,
            &digest.input_ids,
            &digest.output_ids,
            false,
        )
        .is_ok()
        {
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

pub async fn create(req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    save(req, db, principal, &generate_id(), None).await
}

pub async fn update(
    req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let Some(row) = load_digest(db, id).await? else {
        return json_error("not_found", "Digest not found.", 404);
    };
    let digest = DigestRecord::from_row(&row)?;
    if let Err(e) = require_access(
        principal,
        &digest.org_id,
        &digest.input_ids,
        &digest.output_ids,
        false,
    ) {
        return e.into_response();
    }
    save(req, db, principal, id, Some(row_str(&row, "updated_at"))).await
}

async fn save(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
    previous_version: Option<String>,
) -> Result<Response> {
    let body: DigestWriteBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid digest: {e}"), 400),
    };
    if let Some(msg) = validate_digest_body(&body) {
        return json_error("invalid_body", msg, 400);
    }
    let ids = body.destinations.ids();
    if ids.is_empty() || body.input_ids.is_empty() {
        return json_error(
            "invalid_body",
            "Select at least one feed and one mailing list.",
            400,
        );
    }
    let Some(org_id) = lists_single_org(db, &ids).await? else {
        return json_error(
            "invalid_lists",
            "All selected lists must exist and belong to the same org.",
            400,
        );
    };
    if let Err(e) = require_access(
        principal,
        &org_id,
        &body.input_ids,
        &ids,
        body.approval_mode == "auto_send",
    ) {
        return e.into_response();
    }
    let input_ids_json = serde_json::to_string(&body.input_ids)?;
    let feeds = count_query(
        db,
        "SELECT COUNT(*) AS cnt FROM inputs WHERE org_id = ? AND id IN (SELECT value FROM json_each(?))",
        &[org_id.as_str().into(), input_ids_json.clone().into()],
    )
    .await?;
    if feeds != body.input_ids.len() as i64 {
        return json_error(
            "not_found",
            "All selected feeds must belong to the same org as the selected lists.",
            404,
        );
    }

    let now = now_iso();
    let mut values = vec![
        body.name.trim().into(),
        input_ids_json.into(),
        ids[0].clone().into(),
        body.schedule_cron.trim().into(),
        body.window_mode.into(),
        js_i64(body.upcoming_days.max(1)),
        js_bool(body.use_ai),
        body.system_prompt.into(),
        body.approval_mode.into(),
        body.subject_template.into(),
        js_bool(body.enabled),
        now.clone().into(),
        id.into(),
        org_id.as_str().into(),
    ];
    let (sql, status) = if let Some(previous) = previous_version {
        values.push(previous.into());
        (
            "UPDATE digests SET name = ?, input_ids_json = ?, output_id = ?, schedule_cron = ?,
                window_mode = ?, upcoming_days = ?, use_ai = ?, system_prompt = ?,
                approval_mode = ?, subject_template = ?, enabled = ?, updated_at = ?
             WHERE id = ? AND org_id = ? AND updated_at = ?",
            200,
        )
    } else {
        values.push(now.into());
        (
            "INSERT INTO digests (name, input_ids_json, output_id, schedule_cron,
                window_mode, upcoming_days, use_ai, system_prompt, approval_mode,
                subject_template, enabled, updated_at, id, org_id, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            201,
        )
    };
    let mut statements = vec![db.prepare(sql).bind(&values)?];
    statements.extend(target_statements(db, "digest_outputs", id, &ids)?);
    let results = db.batch(statements).await?;
    if results[0].meta()?.and_then(|meta| meta.changes) != Some(1) {
        return json_error(
            "conflict",
            "The digest changed. Reload it and try again.",
            409,
        );
    }
    let row = load_digest(db, id)
        .await?
        .ok_or_else(|| Error::from("Digest not found"))?;
    json_response(&row_to_json(db, &row).await?, status)
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let Some(row) = load_digest(db, id).await? else {
        return json_error("not_found", "Digest not found.", 404);
    };
    let digest = DigestRecord::from_row(&row)?;
    if let Err(e) = require_access(
        principal,
        &digest.org_id,
        &digest.input_ids,
        &digest.output_ids,
        false,
    ) {
        return e.into_response();
    }
    let result = db
        .prepare("DELETE FROM digests WHERE id = ? AND updated_at = ?")
        .bind(&[id.into(), row_str(&row, "updated_at").into()])?
        .run()
        .await?;
    if result.meta()?.and_then(|meta| meta.changes) != Some(1) {
        return json_error(
            "conflict",
            "The digest changed. Reload it and try again.",
            409,
        );
    }
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn dry_run(
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let Some(row) = load_digest(db, id).await? else {
        return json_error("not_found", "Digest not found.", 404);
    };
    let digest = DigestRecord::from_row(&row)?;
    if let Err(e) = require_access(
        principal,
        &digest.org_id,
        &digest.input_ids,
        &digest.output_ids,
        false,
    ) {
        return e.into_response();
    }

    let now_ymd = UtcTime::now().ymd();
    let started_at = now_iso();
    let result = run_digest(env, db, &digest, &now_ymd, &started_at, true).await?;
    json_response(&result, 200)
}

//! D1 binding helpers and typed query utilities.
//!
//! `Option<T>::into::<JsValue>()` turns `None` into `JsValue::UNDEFINED`, which
//! D1 rejects. Always wrap nullable bind arguments in [`js_opt`] / [`js_opt_str`],
//! and convert integer bind arguments to `f64` via [`js_i64`].

use wasm_bindgen::JsValue;
use worker::*;

/// Convert an optional string slice into a D1 bind value (`NULL` when `None`).
pub fn js_opt_str(v: Option<&str>) -> JsValue {
    match v {
        Some(s) => JsValue::from_str(s),
        None => JsValue::null(),
    }
}

/// Convert an `i64` integer into a D1 numeric bind value (`f64`).
pub fn js_i64(v: i64) -> JsValue {
    JsValue::from_f64(v as f64)
}

/// Convert a boolean into a D1 integer bind value (`1.0` or `0.0`).
pub fn js_bool(v: bool) -> JsValue {
    JsValue::from_f64(if v { 1.0 } else { 0.0 })
}

/// Read a string field from a D1 row JSON value.
pub fn row_str(row: &serde_json::Value, key: &str) -> String {
    row.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

/// Read an optional non-empty string field from a D1 row JSON value.
pub fn row_opt_str(row: &serde_json::Value, key: &str) -> Option<String> {
    row.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

/// Read an integer field (stored as SQLite INTEGER) from a D1 row JSON value.
pub fn row_i64(row: &serde_json::Value, key: &str) -> i64 {
    row.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

/// Read a boolean field (stored as SQLite 0/1) from a D1 row JSON value.
pub fn row_bool(row: &serde_json::Value, key: &str) -> bool {
    row_i64(row, key) != 0
}

/// Run a `SELECT COUNT(*) AS cnt ...` query with bindings.
pub async fn count_query(db: &D1Database, sql: &str, params: &[JsValue]) -> Result<i64> {
    let row = db
        .prepare(sql)
        .bind(params)?
        .first::<serde_json::Value>(None)
        .await?;
    Ok(row.as_ref().map(|r| row_i64(r, "cnt")).unwrap_or(0))
}

/// Check and increment a fixed-window rate-limit bucket in D1.
/// Returns `Ok(true)` if the request is allowed, or `Ok(false)` if throttled.
pub async fn check_rate_limit(
    db: &D1Database,
    bucket: &str,
    max_requests: i64,
    window_secs: i64,
    now_secs: i64,
) -> Result<bool> {
    let existing = db
        .prepare("SELECT count, window_start FROM rate_limits WHERE bucket = ?")
        .bind(&[bucket.into()])?
        .first::<serde_json::Value>(None)
        .await?;

    match existing {
        Some(row) => {
            let count = row_i64(&row, "count");
            let window_start = row_i64(&row, "window_start");
            if now_secs - window_start >= window_secs {
                db.prepare("UPDATE rate_limits SET count = 1, window_start = ? WHERE bucket = ?")
                    .bind(&[js_i64(now_secs), bucket.into()])?
                    .run()
                    .await?;
                Ok(true)
            } else if count >= max_requests {
                Ok(false)
            } else {
                db.prepare("UPDATE rate_limits SET count = count + 1 WHERE bucket = ?")
                    .bind(&[bucket.into()])?
                    .run()
                    .await?;
                Ok(true)
            }
        }
        None => {
            db.prepare("INSERT INTO rate_limits (bucket, count, window_start) VALUES (?, 1, ?)")
                .bind(&[bucket.into(), js_i64(now_secs)])?
                .run()
                .await?;
            Ok(true)
        }
    }
}

/// A single destination is the legacy representation. Preserve the first selected list.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Destinations {
    #[serde(default)]
    output_id: Option<String>,
    #[serde(default)]
    output_ids: Option<Vec<String>>,
}

impl Destinations {
    pub fn ids(&self) -> Vec<String> {
        let mut ids = self
            .output_ids
            .clone()
            .unwrap_or_else(|| self.output_id.clone().into_iter().collect());
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| !id.trim().is_empty() && seen.insert(id.clone()));
        ids
    }
}

pub fn output_ids(row: &serde_json::Value) -> Result<Vec<String>> {
    let mut ids: Vec<String> = serde_json::from_str(&row_str(row, "output_ids_json"))?;
    let primary = row_str(row, "output_id");
    if primary.is_empty() || !ids.contains(&primary) {
        return Err(Error::from("Missing primary mailing list"));
    }
    ids.retain(|id| id != &primary);
    ids.insert(0, primary);
    Ok(ids)
}

/// Append to the batch that writes the campaign or digest. A failed parent update
/// must leave its destinations untouched, even if another request changed the row.
pub fn target_statements(
    db: &D1Database,
    table: &str,
    id: &str,
    ids: &[String],
) -> Result<Vec<D1PreparedStatement>> {
    let (delete, insert) = match table {
        "issue_outputs" => (
            "DELETE FROM issue_outputs WHERE issue_id = ? AND changes() > 0",
            "INSERT INTO issue_outputs (issue_id, output_id) SELECT ?, value FROM json_each(?) WHERE changes() > 0",
        ),
        "digest_outputs" => (
            "DELETE FROM digest_outputs WHERE digest_id = ? AND changes() > 0",
            "INSERT INTO digest_outputs (digest_id, output_id) SELECT ?, value FROM json_each(?) WHERE changes() > 0",
        ),
        _ => return Err(Error::from("Unknown mailing list relation")),
    };
    Ok(vec![
        db.prepare(delete).bind(&[id.into()])?,
        db.prepare(insert)
            .bind(&[id.into(), serde_json::to_string(ids)?.into()])?,
    ])
}

/// Verify every list ID exists and belongs to a single org, returning that `org_id`.
pub async fn lists_single_org(db: &D1Database, ids: &[String]) -> Result<Option<String>> {
    if ids.is_empty() {
        return Ok(None);
    }
    let rows = db
        .prepare("SELECT id, org_id FROM outputs WHERE id IN (SELECT value FROM json_each(?))")
        .bind(&[serde_json::to_string(ids)?.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    if rows.len() != ids.len() {
        return Ok(None);
    }
    let first_org = row_str(&rows[0], "org_id");
    if first_org.is_empty() || rows.iter().any(|r| row_str(r, "org_id") != first_org) {
        return Ok(None);
    }
    Ok(Some(first_org))
}

/// Resolve the target org ID for an org-admin write: uses the explicit `requested` org
/// when present, or defaults to the caller's sole admin org when they admin exactly one.
pub fn resolve_admin_org_id(
    principal: &crate::auth::Principal,
    requested: Option<&str>,
) -> std::result::Result<String, &'static str> {
    if let Some(oid) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(oid.to_string());
    }
    if principal.permissions.org_admin_ids.len() == 1 {
        return Ok(principal.permissions.org_admin_ids[0].clone());
    }
    if principal.permissions.org_admin_ids.is_empty() {
        return Err("Org administrator grant is required.");
    }
    Err("Please select an org (orgId is required when you administer multiple orgs).")
}

/// Read an optional query parameter from a request URL.
pub fn query_param(req: &Request, key: &str) -> Option<String> {
    req.url().ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.trim().to_string())
            .filter(|s| !s.is_empty())
    })
}

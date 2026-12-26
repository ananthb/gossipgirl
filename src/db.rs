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

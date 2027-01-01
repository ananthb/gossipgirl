//! Scheduled digest evaluation (5-field UTC cron) and hourly runner.

use worker::*;

use crate::db::row_str;
use crate::digest::consolidator::{record_digest_run, run_digest, DigestRecord, DIGEST_QUERY};
use crate::helpers::now_iso;

/// Parsed UTC timestamp fields used to match digest cron schedules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UtcTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// Sunday = 0, Monday = 1, ..., Saturday = 6.
    pub weekday: u32,
}

impl UtcTime {
    pub fn now() -> Self {
        let d = js_sys::Date::new_0();
        Self {
            year: d.get_utc_full_year() as i32,
            month: d.get_utc_month() + 1,
            day: d.get_utc_date(),
            hour: d.get_utc_hours(),
            minute: d.get_utc_minutes(),
            weekday: d.get_utc_day(),
        }
    }

    pub fn ymd(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn hour_bucket(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}",
            self.year, self.month, self.day, self.hour
        )
    }
}

/// Evaluate whether a standard 5-field cron expression (`min hour dom month dow`)
/// matches `time` at hourly granularity (used by the hourly Cloudflare Worker cron).
/// Validates the minute field syntax (`0..=59`) without failing on non-zero minutes
/// or slight trigger jitter (e.g. `:01`).
pub fn cron_matches_hour(expr: &str, time: &UtcTime) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    let minute_valid = (0..=59).any(|m| field_matches(fields[0], m, 0, 59, false));
    minute_valid
        && field_matches(fields[1], time.hour, 0, 23, false)
        && field_matches(fields[2], time.day, 1, 31, false)
        && field_matches(fields[3], time.month, 1, 12, false)
        && field_matches(fields[4], time.weekday, 0, 7, true)
}

/// Evaluate whether a standard 5-field cron expression (`min hour dom month dow`)
/// matches `time`. Supports `*`, `*/step`, single values, ranges `a-b`, comma lists,
/// and Sunday as either `0` or `7`.
#[allow(dead_code)]
pub fn cron_matches(expr: &str, time: &UtcTime) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    field_matches(fields[0], time.minute, 0, 59, false)
        && field_matches(fields[1], time.hour, 0, 23, false)
        && field_matches(fields[2], time.day, 1, 31, false)
        && field_matches(fields[3], time.month, 1, 12, false)
        && field_matches(fields[4], time.weekday, 0, 7, true)
}

fn field_matches(field: &str, value: u32, min: u32, max: u32, is_dow: bool) -> bool {
    field.split(',').any(|part| {
        let part = part.trim();
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => match s.parse::<u32>() {
                Ok(n) if n > 0 => (r, n),
                _ => return false,
            },
            None => (part, 1),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            match (a.parse::<u32>(), b.parse::<u32>()) {
                (Ok(sa), Ok(eb)) if sa <= eb && sa >= min && eb <= max => (sa, eb),
                _ => return false,
            }
        } else {
            match range_part.parse::<u32>() {
                Ok(n) if n >= min && n <= max => (n, n),
                _ => return false,
            }
        };

        let candidates = if is_dow && value == 0 {
            [Some(0), Some(7)]
        } else {
            [Some(value), None]
        };
        candidates
            .into_iter()
            .flatten()
            .any(|v| v >= start && v <= end && (v - start).is_multiple_of(step))
    })
}

/// Execute all enabled digests whose cron schedule matches the current UTC hour.
pub async fn run_scheduled(env: &Env) -> Result<()> {
    let db = env.d1("DB")?;
    let now = UtcTime::now();
    let hour_bucket = now.hour_bucket();
    let now_ymd = now.ymd();
    let started_at = now_iso();

    let rows = db
        .prepare(format!("{DIGEST_QUERY} WHERE d.enabled = 1"))
        .all()
        .await?
        .results::<serde_json::Value>()?;

    for row in &rows {
        let schedule = row_str(row, "schedule_cron");
        if !cron_matches_hour(&schedule, &now) {
            continue;
        }
        let last_run_at = row
            .get("last_run_at")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        if let Some(last) = last_run_at.as_deref() {
            if last.starts_with(&hour_bucket) {
                continue;
            }
        }

        let digest = match DigestRecord::from_row(row) {
            Ok(digest) => digest,
            Err(e) => {
                console_log!(
                    "digest scheduler: invalid digest {}: {e}",
                    row_str(row, "id")
                );
                continue;
            }
        };

        if let Err(e) = run_digest(env, &db, &digest, &now_ymd, &started_at, false).await {
            let err_msg = e.to_string();
            console_log!("digest scheduler: failed for {}: {err_msg}", digest.id);
            let has_run = match db
                .prepare("SELECT 1 FROM digest_runs WHERE digest_id = ? AND started_at = ? LIMIT 1")
                .bind(&[digest.id.clone().into(), started_at.clone().into()])
            {
                Ok(stmt) => stmt
                    .first::<serde_json::Value>(None)
                    .await
                    .ok()
                    .flatten()
                    .is_some(),
                Err(_) => false,
            };
            if !has_run {
                let finished = now_iso();
                if let Err(rec_err) = record_digest_run(
                    &db,
                    &digest.id,
                    "failed",
                    0,
                    None,
                    Some(&err_msg),
                    &started_at,
                    &finished,
                )
                .await
                {
                    console_log!(
                        "digest scheduler: failed to record failure for {}: {rec_err}",
                        digest.id
                    );
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_matcher_handles_wildcards_ranges_steps_lists_and_sunday_7() {
        let monday_9am = UtcTime {
            year: 2026,
            month: 10,
            day: 12,
            hour: 9,
            minute: 0,
            weekday: 1,
        };
        assert!(cron_matches("0 9 * * 1", &monday_9am));
        assert!(cron_matches("0 */3 * * *", &monday_9am));
        assert!(cron_matches("0 8-10 * * 1,3,5", &monday_9am));
        assert!(!cron_matches("0 10 * * 1", &monday_9am));
        assert!(!cron_matches("0 9 * * 2", &monday_9am));
        assert!(!cron_matches("bad cron", &monday_9am));

        let sunday = UtcTime {
            weekday: 0,
            ..monday_9am
        };
        assert!(cron_matches("0 9 * * 0", &sunday));
        assert!(cron_matches("0 9 * * 7", &sunday));

        let monday_901 = UtcTime {
            minute: 1,
            ..monday_9am
        };
        assert!(cron_matches_hour("0 9 * * 1", &monday_901));
        assert!(cron_matches_hour("30 9 * * 1", &monday_9am));
        assert!(!cron_matches_hour("99 9 * * 1", &monday_9am));
        assert!(!cron_matches_hour("30 10 * * 1", &monday_9am));
    }
}

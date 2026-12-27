//! Shared pure utilities and runtime environment helpers.

use sha2::{Digest, Sha256};
use worker::*;

/// Generate a random UUID v4 identifier.
pub fn generate_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Generate a cryptographically random 32-byte hex token.
pub fn generate_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::from(format!("getrandom failed: {e}")))?;
    Ok(hex_encode(&bytes))
}

/// Hex-encode bytes as lowercase ASCII.
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Decode a lowercase or uppercase hex string.
pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let trimmed = s.trim();
    if trimmed.is_empty() || !trimmed.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let bytes = trimmed.as_bytes();
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Compute lowercase hex SHA-256 digest of a UTF-8 string.
pub fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex_encode(&h.finalize())
}

/// Current ISO-8601 UTC timestamp via JS `Date`.
pub fn now_iso() -> String {
    js_sys::Date::new_0()
        .to_iso_string()
        .as_string()
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".to_string())
}

/// Current Unix epoch timestamp in seconds.
pub fn now_epoch_secs() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

/// Return true iff `DEV_MODE` is `"1"` or `"true"` (case-insensitive).
pub fn is_dev_mode(env: &Env) -> bool {
    env.var("DEV_MODE")
        .map(|v| is_dev_mode_value(&v.to_string()))
        .unwrap_or(false)
}

/// Pure helper evaluating a `DEV_MODE` string value.
pub fn is_dev_mode_value(val: &str) -> bool {
    let trimmed = val.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

/// Read an env var as a trimmed non-empty string.
pub fn env_opt(env: &Env, name: &str) -> Option<String> {
    env.var(name)
        .ok()
        .map(|v| v.to_string().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Resolve a plain Worker secret or an account Secrets Store binding.
pub async fn read_secret(env: &Env, name: &str) -> Result<Option<String>> {
    let binding = js_sys::Reflect::get(env.as_ref(), &wasm_bindgen::JsValue::from_str(name))?;
    if binding.is_undefined() || binding.is_null() {
        return Ok(None);
    }
    let value = if let Some(text) = binding.as_string() {
        Some(text)
    } else {
        // The binding's JS constructor varies by runtime. Use the SDK's typed
        // get() rather than checking its constructor or casting a cross-realm promise.
        SecretStore::from(binding).get().await?
    };
    Ok(value.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
}

pub async fn secret_async(env: &Env, name: &str) -> Option<String> {
    read_secret(env, name).await.ok().flatten()
}

/// Display name for this deployment.
pub fn app_name(env: &Env) -> String {
    env_opt(env, "APP_NAME").unwrap_or_else(|| "GossipGirl".to_string())
}

/// Normalized public base URL without trailing slash.
pub fn public_base_url(env: &Env, req: Option<&Request>) -> String {
    if let Some(base) = env_opt(env, "PUBLIC_BASE_URL") {
        return base.trim_end_matches('/').to_string();
    }
    if let Some(r) = req {
        if let Ok(url) = r.url() {
            if let Some(host) = url.host_str() {
                let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
                return format!("{}://{host}{port}", url.scheme());
            }
        }
    }
    "https://lists.example.com".to_string()
}

/// Escape text for safe insertion into HTML text nodes or double-quoted attributes.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Normalize an email address for storage/lookup and reject basic malformed shapes.
pub fn normalize_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 254 {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (local, domain) = trimmed.split_once('@')?;
    if local.is_empty() || domain.is_empty() || domain.contains('@') || !domain.contains('.') {
        return None;
    }
    if domain.starts_with('.') || domain.ends_with('.') || domain.contains("..") {
        return None;
    }
    Some(trimmed)
}

/// Normalize a phone number to E.164 (`+<7..15 digits>`).
/// Strips whitespace, hyphens, parentheses, and dots; accepts `00` international prefix.
#[cfg_attr(not(feature = "whatsapp"), allow(dead_code))]
pub fn normalize_phone(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_prefix = if let Some(rest) = trimmed.strip_prefix('+') {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("00") {
        rest
    } else {
        trimmed
    };
    let mut digits = String::with_capacity(without_prefix.len());
    for ch in without_prefix.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if matches!(ch, ' ' | '-' | '(' | ')' | '.') {
            continue;
        } else {
            return None;
        }
    }
    if !(7..=15).contains(&digits.len()) || digits.starts_with('0') {
        return None;
    }
    Some(format!("+{digits}"))
}

/// Derive a URL-safe slug from a display name.
pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "list".to_string()
    } else {
        out
    }
}

/// JSON success response helper.
pub fn json_response<T: serde::Serialize>(value: &T, status: u16) -> Result<Response> {
    let body = serde_json::to_string(value).map_err(|e| Error::from(format!("json: {e}")))?;
    let headers = Headers::new();
    headers.set("Content-Type", "application/json; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::ok(body)?
        .with_status(status)
        .with_headers(headers))
}

/// JSON error response helper.
pub fn json_error(code: &str, message: &str, status: u16) -> Result<Response> {
    json_response(
        &serde_json::json!({
            "error": code,
            "message": message,
        }),
        status,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_mode_value_matches_expected_flags() {
        assert!(is_dev_mode_value("1"));
        assert!(is_dev_mode_value(" true "));
        assert!(is_dev_mode_value("TRUE"));
        assert!(!is_dev_mode_value("0"));
        assert!(!is_dev_mode_value("false"));
        assert!(!is_dev_mode_value("yes"));
    }

    #[test]
    fn email_normalization_checks_shape() {
        assert_eq!(
            normalize_email("  Reader@Example.COM "),
            Some("reader@example.com".to_string())
        );
        assert_eq!(normalize_email("bad"), None);
        assert_eq!(normalize_email("a@b"), None);
        assert_eq!(normalize_email("a@b..com"), None);
        assert_eq!(normalize_email("a\r\n@example.com"), None);
        assert_eq!(normalize_email("a@b@example.com"), None);
    }

    #[test]
    fn hex_roundtrip_and_sha256() {
        let raw = b"\x00\xab\xff";
        assert_eq!(hex_encode(raw), "00abff");
        assert_eq!(hex_decode("00abFF").as_deref(), Some(raw.as_slice()));
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn slugify_produces_clean_slugs() {
        assert_eq!(slugify("Weekly Digest!"), "weekly-digest");
        assert_eq!(slugify("  Events -- 2026  "), "events-2026");
        assert_eq!(slugify("!!!"), "list");
    }

    #[test]
    fn escape_html_neutralizes_markup() {
        assert_eq!(
            escape_html("<script>\"a&b\"</script>"),
            "&lt;script&gt;&quot;a&amp;b&quot;&lt;/script&gt;"
        );
    }
}

//! Email transport abstraction, header allowlist, and `From` formatting.

pub mod cloudflare;
pub mod render;

use worker::*;

pub use cloudflare::CloudflareEmailTransport;

/// Structured outbound email passed to an [`EmailTransport`].
#[derive(Clone, Debug)]
pub struct OutboundEmail {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub reply_to: Option<String>,
    pub headers: Vec<(String, String)>,
}

/// Pluggable outbound email transport.
#[allow(async_fn_in_trait)]
pub trait EmailTransport {
    async fn send(&self, email: &OutboundEmail) -> Result<()>;
}

/// Allowlist of custom headers permitted by Cloudflare Email Service.
/// First-class fields (`From`, `To`, `Subject`, `Reply-To`, `Content-Type`,
/// `MIME-Version`, …) are rejected by the runtime and fail the entire send if
/// passed through `headers`.
pub fn is_allowed_header(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() || name.contains(['\r', '\n', ':']) {
        return false;
    }
    if lower.starts_with("x-") {
        return true;
    }
    matches!(
        lower.as_str(),
        "in-reply-to"
            | "references"
            | "list-unsubscribe"
            | "list-unsubscribe-post"
            | "list-id"
            | "list-archive"
            | "list-help"
            | "list-owner"
            | "list-post"
            | "list-subscribe"
            | "precedence"
            | "auto-submitted"
            | "content-language"
            | "keywords"
            | "comments"
            | "organization"
    )
}

/// Format an RFC 5322 `"Display Name" <addr>` sender header value, stripping
/// any CR/LF control characters and quoting/escaping the display name.
pub fn format_from(display_name: &str, email: &str) -> Result<String> {
    let addr = crate::helpers::normalize_email(email)
        .ok_or_else(|| Error::from("Invalid From email address"))?;
    let clean_name: String = display_name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if clean_name.is_empty() {
        return Ok(addr);
    }
    let escaped = clean_name.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!("\"{escaped}\" <{addr}>"))
}

/// Filter a header list to only allowed custom headers without CRLF injection.
pub fn filter_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(k, v)| is_allowed_header(k) && !v.contains(['\r', '\n']))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_allowlist_accepts_list_headers_and_rejects_content_type() {
        assert!(is_allowed_header("List-Unsubscribe"));
        assert!(is_allowed_header("list-unsubscribe-post"));
        assert!(is_allowed_header("Auto-Submitted"));
        assert!(is_allowed_header("X-GossipGirl-Issue"));

        assert!(!is_allowed_header("Content-Type"));
        assert!(!is_allowed_header("content-type"));
        assert!(!is_allowed_header("From"));
        assert!(!is_allowed_header("To"));
        assert!(!is_allowed_header("Subject"));
        assert!(!is_allowed_header("Reply-To"));
        assert!(!is_allowed_header("MIME-Version"));
        assert!(!is_allowed_header("X-Bad\r\nHeader"));
    }

    #[test]
    fn format_from_quotes_escapes_and_strips_controls() {
        assert_eq!(
            format_from("Weekly Dispatch", "News@Example.COM").unwrap(),
            "\"Weekly Dispatch\" <news@example.com>"
        );
        assert_eq!(
            format_from("The \"Daily\" Note\r\nBcc: x@y.z", "hello@example.com").unwrap(),
            "\"The \\\"Daily\\\" NoteBcc: x@y.z\" <hello@example.com>"
        );
        assert_eq!(
            format_from("   ", "hello@example.com").unwrap(),
            "hello@example.com"
        );
        assert!(format_from("Team", "not-an-email").is_err());
    }

    #[test]
    fn filter_headers_drops_disallowed_and_crlf_values() {
        let input = vec![
            ("Content-Type".to_string(), "text/html".to_string()),
            (
                "List-Unsubscribe".to_string(),
                "<https://lists.example.com/unsub>".to_string(),
            ),
            ("X-Evil".to_string(), "ok\r\nInjected: 1".to_string()),
            ("X-Issue-Id".to_string(), "abc-123".to_string()),
        ];
        let out = filter_headers(&input);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "List-Unsubscribe");
        assert_eq!(out[1].0, "X-Issue-Id");
    }
}

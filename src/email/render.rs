//! Responsive HTML and plain-text email rendering from Markdown with per-list branding.

use pulldown_cmark::{html, Options, Parser};
use serde::{Deserialize, Serialize};

use crate::helpers::escape_html;

/// Render Markdown into HTML using `pulldown-cmark`.
pub fn markdown_to_html(markdown: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(markdown, options);
    let mut out = String::new();
    html::push_html(&mut out, parser);
    out
}

/// Per-list email branding stored in `outputs.branding_json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailBranding {
    #[serde(default)]
    pub brand_name: String,
    #[serde(default)]
    pub logo_url: String,
    #[serde(default)]
    pub accent_color: String,
    #[serde(default)]
    pub site_url: String,
    #[serde(default)]
    pub footer_text: String,
}

impl EmailBranding {
    /// Parse `outputs.branding_json`, falling back to `fallback_brand` and `fallback_logo`.
    pub fn from_json(raw: Option<&str>, fallback_brand: &str, fallback_logo: Option<&str>) -> Self {
        let mut parsed: Self = raw
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        if parsed.brand_name.trim().is_empty() {
            parsed.brand_name = fallback_brand.trim().to_string();
        }
        if parsed.logo_url.trim().is_empty() {
            if let Some(logo) = fallback_logo {
                parsed.logo_url = logo.trim().to_string();
            }
        }
        parsed
    }
}

fn valid_hex_color(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let hex = s.strip_prefix('#')?;
    if (hex.len() == 3 || hex.len() == 6) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

fn valid_http_url(raw: &str) -> Option<&str> {
    let s = raw.trim();
    if s.starts_with("https://") || s.starts_with("http://") {
        Some(s)
    } else {
        None
    }
}

/// Optional footer links appended to rendered emails.
pub struct EmailFooter<'a> {
    pub list_name: &'a str,
    pub unsubscribe_url: Option<&'a str>,
    pub manage_url: Option<&'a str>,
}

/// Wrap an HTML body fragment in a clean, responsive, email-client-safe shell
/// using per-list [`EmailBranding`].
pub fn wrap_html_branded(
    subject: &str,
    branding: &EmailBranding,
    body_html: &str,
    footer: &EmailFooter<'_>,
) -> String {
    let safe_subject = escape_html(subject);
    let safe_brand = escape_html(&branding.brand_name);
    let safe_list = escape_html(footer.list_name);

    let accent_border = match valid_hex_color(&branding.accent_color) {
        Some(hex) => format!("border-top:4px solid {};", escape_html(hex)),
        None => String::new(),
    };

    let header_mark = match valid_http_url(&branding.logo_url) {
        Some(url) => format!(
            "<img src=\"{}\" alt=\"{safe_brand}\" width=\"36\" height=\"36\" style=\"display:inline-block;vertical-align:middle;border-radius:8px;margin-right:10px;\">",
            escape_html(url)
        ),
        None => String::new(),
    };

    let brand_span = format!(
        "<span style=\"font-size:16px;font-weight:600;color:#1b1d21;vertical-align:middle;\">{safe_brand}</span>"
    );
    let header_inner = match valid_http_url(&branding.site_url) {
        Some(url) => format!(
            "<a href=\"{}\" style=\"text-decoration:none;color:#1b1d21;\">{header_mark}{brand_span}</a>",
            escape_html(url)
        ),
        None => format!("{header_mark}{brand_span}"),
    };

    let custom_footer_html = if branding.footer_text.trim().is_empty() {
        String::new()
    } else {
        format!(
            "<p style=\"margin:0 0 8px;\">{}</p>",
            escape_html(branding.footer_text.trim())
        )
    };

    let mut links = Vec::new();
    if let Some(manage) = footer.manage_url {
        links.push(format!(
            "<a href=\"{}\" style=\"color:#5b5f66;text-decoration:underline;\">Manage preferences</a>",
            escape_html(manage)
        ));
    }
    if let Some(unsub) = footer.unsubscribe_url {
        links.push(format!(
            "<a href=\"{}\" style=\"color:#5b5f66;text-decoration:underline;\">Unsubscribe</a>",
            escape_html(unsub)
        ));
    }
    let links_html = if links.is_empty() {
        String::new()
    } else {
        format!(
            "<p style=\"margin:8px 0 0;\">{}</p>",
            links.join(" &middot; ")
        )
    };

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{safe_subject}</title>
</head>
<body style="margin:0;padding:0;background:#f5f4f0;color:#1b1d21;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;line-height:1.6;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background:#f5f4f0;padding:24px 12px;">
<tr><td align="center">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:600px;background:#ffffff;border:1px solid #e6e3dc;{accent_border}border-radius:12px;overflow:hidden;">
<tr><td style="padding:20px 28px;border-bottom:1px solid #eceae4;">
{header_inner}
</td></tr>
<tr><td style="padding:28px;font-size:15px;color:#1b1d21;">
{body_html}
</td></tr>
<tr><td style="padding:18px 28px;background:#faf9f6;border-top:1px solid #eceae4;font-size:12px;color:#5b5f66;">
{custom_footer_html}<p style="margin:0;">You are receiving this email from <strong>{safe_list}</strong>.</p>
{links_html}
</td></tr>
</table>
</td></tr>
</table>
</body>
</html>"#
    )
}

/// Convenience wrapper for callers without per-list branding overrides.
#[allow(dead_code)]
pub fn wrap_html(
    subject: &str,
    brand_name: &str,
    logo_url: Option<&str>,
    body_html: &str,
    footer: &EmailFooter<'_>,
) -> String {
    let branding = EmailBranding::from_json(None, brand_name, logo_url);
    wrap_html_branded(subject, &branding, body_html, footer)
}

/// Build a plain-text companion body with footer links.
pub fn wrap_text(markdown: &str, footer: &EmailFooter<'_>) -> String {
    let mut out = markdown.trim().to_string();
    out.push_str("\n\n---\n");
    out.push_str(&format!(
        "You are receiving this email from {}.\n",
        footer.list_name
    ));
    if let Some(manage) = footer.manage_url {
        out.push_str(&format!("Manage preferences: {manage}\n"));
    }
    if let Some(unsub) = footer.unsubscribe_url {
        out.push_str(&format!("Unsubscribe: {unsub}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_html_includes_logo_and_footer_links() {
        let rendered = markdown_to_html("# Hello\n\nWelcome to **GossipGirl**.");
        let footer = EmailFooter {
            list_name: "Weekly Notes",
            unsubscribe_url: Some("https://lists.example.com/subscription/unsub/tok"),
            manage_url: Some("https://lists.example.com/subscription/manage/tok"),
        };
        let html_doc = wrap_html(
            "Issue #1",
            "GossipGirl",
            Some("https://lists.example.com/logo.png"),
            &rendered,
            &footer,
        );
        assert!(html_doc.contains("<h1>Hello</h1>"));
        assert!(html_doc.contains("<strong>GossipGirl</strong>"));
        assert!(html_doc.contains("https://lists.example.com/logo.png"));
        assert!(html_doc.contains("Weekly Notes"));
        assert!(html_doc.contains("Unsubscribe"));
        assert!(html_doc.contains("Manage preferences"));
    }

    #[test]
    fn wrap_html_branded_applies_accent_site_link_and_footer() {
        let branding = EmailBranding::from_json(
            Some(
                r##"{"brandName":"Lila Arts Centre","accentColor":"#b83b2a","siteUrl":"https://lilaartscentre.com","footerText":"Bengaluru, India"}"##,
            ),
            "Fallback",
            None,
        );
        let footer = EmailFooter {
            list_name: "Events",
            unsubscribe_url: None,
            manage_url: None,
        };
        let doc = wrap_html_branded("Spring Recital", &branding, "<p>Join us</p>", &footer);
        assert!(doc.contains("border-top:4px solid #b83b2a;"));
        assert!(doc.contains("https://lilaartscentre.com"));
        assert!(doc.contains("Lila Arts Centre"));
        assert!(doc.contains("Bengaluru, India"));
    }
}

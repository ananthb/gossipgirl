//! Responsive HTML and plain-text email rendering from Markdown.

use pulldown_cmark::{html, Options, Parser};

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

/// Optional footer links appended to rendered emails.
pub struct EmailFooter<'a> {
    pub list_name: &'a str,
    pub unsubscribe_url: Option<&'a str>,
    pub manage_url: Option<&'a str>,
}

/// Wrap an HTML body fragment in a clean, responsive, email-client-safe shell.
pub fn wrap_html(
    subject: &str,
    brand_name: &str,
    logo_url: Option<&str>,
    body_html: &str,
    footer: &EmailFooter<'_>,
) -> String {
    let safe_subject = escape_html(subject);
    let safe_brand = escape_html(brand_name);
    let safe_list = escape_html(footer.list_name);

    let header_mark = match logo_url.filter(|u| u.starts_with("https://") || u.starts_with("http://"))
    {
        Some(url) => format!(
            "<img src=\"{}\" alt=\"{safe_brand}\" width=\"36\" height=\"36\" style=\"display:inline-block;vertical-align:middle;border-radius:8px;margin-right:10px;\">",
            escape_html(url)
        ),
        None => String::new(),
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
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:600px;background:#ffffff;border:1px solid #e6e3dc;border-radius:12px;overflow:hidden;">
<tr><td style="padding:20px 28px;border-bottom:1px solid #eceae4;">
{header_mark}<span style="font-size:16px;font-weight:600;color:#1b1d21;vertical-align:middle;">{safe_brand}</span>
</td></tr>
<tr><td style="padding:28px;font-size:15px;color:#1b1d21;">
{body_html}
</td></tr>
<tr><td style="padding:18px 28px;background:#faf9f6;border-top:1px solid #eceae4;font-size:12px;color:#5b5f66;">
<p style="margin:0;">You are receiving this email from <strong>{safe_list}</strong>.</p>
{links_html}
</td></tr>
</table>
</td></tr>
</table>
</body>
</html>"#
    )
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
}

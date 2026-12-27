//! Cloudflare Email Service transports:
//! 1. `CloudflareEmailTransport`: built-in Worker `[[send_email]]` binding (`EMAIL`).
//! 2. `CloudflareApiEmailTransport`: BYO Cloudflare account REST API
//!    (`POST /client/v4/accounts/{account_id}/email/sending/send`).

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use worker::*;

use crate::crypto::decrypt_secret;
use crate::email::{filter_headers, EmailTransport, OutboundEmail};

#[wasm_bindgen]
extern "C" {
    type SendEmailBinding;

    #[wasm_bindgen(method)]
    fn send(this: &SendEmailBinding, message: &JsValue) -> js_sys::Promise;
}

/// Sends email through the Worker's `EMAIL` (`[[send_email]]`) binding.
pub struct CloudflareEmailTransport<'a> {
    env: &'a Env,
}

impl<'a> CloudflareEmailTransport<'a> {
    pub fn new(env: &'a Env) -> Self {
        Self { env }
    }
}

impl EmailTransport for CloudflareEmailTransport<'_> {
    async fn send(&self, outbound: &OutboundEmail) -> Result<()> {
        let env_js: JsValue = self.env.clone().into();
        let binding = js_sys::Reflect::get(&env_js, &"EMAIL".into())
            .map_err(|_| Error::from("Missing EMAIL binding"))?;
        if binding.is_undefined() || binding.is_null() {
            return Err(Error::from("EMAIL binding is not configured"));
        }
        let send_email: SendEmailBinding = binding.unchecked_into();

        let obj = js_sys::Object::new();
        set_str(&obj, "from", &outbound.from)?;
        set_str(&obj, "to", &outbound.to)?;
        set_str(&obj, "subject", &outbound.subject)?;
        if let Some(text) = &outbound.text {
            set_str(&obj, "text", text)?;
        }
        if let Some(html) = &outbound.html {
            set_str(&obj, "html", html)?;
        }
        if let Some(reply_to) = &outbound.reply_to {
            set_str(&obj, "replyTo", reply_to)?;
        }
        if !outbound.headers.is_empty() {
            let safe_headers = filter_headers(&outbound.headers);
            if safe_headers.len() < outbound.headers.len() {
                console_log!(
                    "email: dropped {} disallowed or unsafe header(s)",
                    outbound.headers.len() - safe_headers.len()
                );
            }
            if !safe_headers.is_empty() {
                let headers = js_sys::Object::new();
                for (name, value) in &safe_headers {
                    set_str(&headers, name, value)?;
                }
                js_sys::Reflect::set(&obj, &"headers".into(), &headers.into())
                    .map_err(|_| Error::from("set headers"))?;
            }
        }

        let promise = send_email.send(&obj.into());
        wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|e| Error::from(format!("send_email failed: {}", describe_js_error(&e))))?;
        Ok(())
    }
}

/// Sends email through a tenant's own Cloudflare account via the Email Sending REST API.
pub struct CloudflareApiEmailTransport {
    account_id: String,
    api_token: String,
}

impl CloudflareApiEmailTransport {
    pub fn new(account_id: String, api_token: String) -> Self {
        Self {
            account_id,
            api_token,
        }
    }
}

impl EmailTransport for CloudflareApiEmailTransport {
    async fn send(&self, outbound: &OutboundEmail) -> Result<()> {
        let acct = self.account_id.trim();
        let tok = self.api_token.trim();
        if acct.is_empty() || tok.is_empty() {
            return Err(Error::from(
                "Cloudflare Email API account requires accountId and API token",
            ));
        }
        let url =
            format!("https://api.cloudflare.com/client/v4/accounts/{acct}/email/sending/send");
        let mut payload = serde_json::json!({
            "from": outbound.from,
            "to": outbound.to,
            "subject": outbound.subject,
        });
        if let Some(obj) = payload.as_object_mut() {
            if let Some(text) = &outbound.text {
                obj.insert("text".to_string(), serde_json::Value::String(text.clone()));
            }
            if let Some(html) = &outbound.html {
                obj.insert("html".to_string(), serde_json::Value::String(html.clone()));
            }
            if let Some(reply_to) = &outbound.reply_to {
                obj.insert(
                    "reply_to".to_string(),
                    serde_json::Value::String(reply_to.clone()),
                );
            }
            let safe_headers = filter_headers(&outbound.headers);
            if !safe_headers.is_empty() {
                let mut hdr_map = serde_json::Map::new();
                for (k, v) in safe_headers {
                    hdr_map.insert(k, serde_json::Value::String(v));
                }
                obj.insert("headers".to_string(), serde_json::Value::Object(hdr_map));
            }
        }

        let headers = Headers::new();
        headers.set("Authorization", &format!("Bearer {tok}"))?;
        headers.set("Content-Type", "application/json")?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(JsValue::from_str(&payload.to_string())));
        let req = Request::new_with_init(&url, &init)?;
        let mut resp = Fetch::Request(req).send().await?;
        let status = resp.status_code();
        if !(200..300).contains(&status) {
            let body: String = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect();
            return Err(Error::from(format!(
                "Cloudflare Email API HTTP {status}: {body}"
            )));
        }
        Ok(())
    }
}

/// Dispatch an outbound email via either the built-in `[[send_email]]` binding
/// (`cloudflare_email`) or a tenant's BYO Cloudflare API credentials (`cloudflare_api`).
pub async fn send_via_email_account(
    env: &Env,
    provider: Option<&str>,
    acct_cfg: &serde_json::Value,
    secret_encrypted: Option<&str>,
    outbound: &OutboundEmail,
) -> Result<()> {
    match provider.unwrap_or("cloudflare_email") {
        "cloudflare_api" => {
            let account_id = acct_cfg
                .get("accountId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let enc = secret_encrypted
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    Error::from("Cloudflare Email API account has no stored API token")
                })?;
            let token = decrypt_secret(env, enc).await?;
            CloudflareApiEmailTransport::new(account_id, token)
                .send(outbound)
                .await
        }
        _ => CloudflareEmailTransport::new(env).send(outbound).await,
    }
}

fn set_str(obj: &js_sys::Object, key: &str, value: &str) -> Result<()> {
    js_sys::Reflect::set(obj, &key.into(), &JsValue::from_str(value))
        .map_err(|_| Error::from(format!("set {key}")))?;
    Ok(())
}

fn describe_js_error(e: &JsValue) -> String {
    let get = |k: &str| -> Option<String> {
        js_sys::Reflect::get(e, &k.into())
            .ok()
            .and_then(|v| v.as_string())
            .filter(|s| !s.is_empty())
    };
    match (get("name"), get("message")) {
        (Some(n), Some(m)) => format!("{n}: {m}"),
        (None, Some(m)) => m,
        (Some(n), None) => n,
        (None, None) => format!("{e:?}"),
    }
}

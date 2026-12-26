//! Cloudflare Email Service `[[send_email]]` transport using the structured API.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use worker::*;

use crate::email::{filter_headers, EmailTransport, OutboundEmail};

#[wasm_bindgen]
extern "C" {
    type SendEmailBinding;

    #[wasm_bindgen(method)]
    fn send(this: &SendEmailBinding, message: &JsValue) -> js_sys::Promise;
}

/// Sends email through the Worker's `EMAIL` binding.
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

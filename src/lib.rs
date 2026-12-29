//! # gossipgirl
//!
//! Self-hostable newsletter, double opt-in subscription, and AI-assisted digest
//! studio built as a single-instance Rust Cloudflare Worker.

use worker::*;

mod api;
mod auth;
mod crypto;
mod db;
mod digest;
mod email;
mod helpers;
mod inputs;
mod instagram;
mod queue;
mod shell;
mod signup;
mod types;
#[cfg(feature = "whatsapp")]
mod whatsapp;

use helpers::{app_name, is_dev_mode};

fn add_security_headers(resp: &mut Response) -> Result<()> {
    let headers = resp.headers_mut();
    headers.set("X-Frame-Options", "DENY")?;
    headers.set("X-Content-Type-Options", "nosniff")?;
    headers.set("Referrer-Policy", "strict-origin-when-cross-origin")?;
    headers.set(
        "Permissions-Policy",
        "camera=(), microphone=(), geolocation=()",
    )?;
    headers.set(
        "Content-Security-Policy",
        "default-src 'self'; \
         script-src 'self' https://static.cloudflareinsights.com; \
         style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
         font-src 'self' https://fonts.gstatic.com; \
         img-src 'self' data: https:; \
         connect-src 'self' https://cloudflareinsights.com; \
         base-uri 'self'; \
         form-action 'self'; \
         object-src 'none'",
    )?;
    Ok(())
}

fn serve_shell(env: &Env, status: u16) -> Result<Response> {
    let headers = Headers::new();
    headers.set("Content-Type", "text/html; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::ok(shell::html(&app_name(env)))?
        .with_status(status)
        .with_headers(headers))
}

fn is_app_route(path: &str) -> bool {
    matches!(
        path,
        "/" | "/index.html"
            | "/login"
            | "/app"
            | "/content"
            | "/inputs"
            | "/outputs"
            | "/subscribers"
            | "/issues"
            | "/digests"
            | "/team"
            | "/people"
            | "/account"
    ) || path.starts_with("/app/")
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    console_error_panic_hook::set_once();
    let mut resp = handle_request(req, &env).await?;
    let is_html = resp
        .headers()
        .get("Content-Type")
        .ok()
        .flatten()
        .is_some_and(|ct| ct.contains("text/html"));
    if is_html {
        add_security_headers(&mut resp)?;
    }
    Ok(resp)
}

#[event(queue)]
async fn queue(message_batch: MessageBatch<()>, env: Env, _ctx: Context) -> Result<()> {
    console_error_panic_hook::set_once();
    queue::send::process_batch(message_batch, env).await
}

#[event(scheduled)]
async fn scheduled(_event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    console_error_panic_hook::set_once();
    if let Ok(db) = env.d1("DB") {
        if let Err(e) = instagram::refresh_expiring_tokens(&env, &db).await {
            console_log!("instagram token refresh failed: {e}");
        }
    }
    if let Err(e) = digest::scheduler::run_scheduled(&env).await {
        console_log!("scheduled digest run failed: {e}");
    }
}

async fn handle_request(req: Request, env: &Env) -> Result<Response> {
    let url = req.url()?;
    let path = url.path();
    let method = req.method();

    if path == "/health" {
        return helpers::json_response(
            &serde_json::json!({
                "ok": true,
                "app": app_name(env),
                "devMode": is_dev_mode(env),
            }),
            200,
        );
    }

    if path == "/api" || path.starts_with("/api/") {
        return api::handle(req, env.clone(), path).await;
    }

    if path.starts_with("/auth/") {
        return auth::handle(req, env.clone(), path, method).await;
    }

    if path.starts_with("/subscription/") {
        return signup::handle_public_subscription(req, env.clone(), path).await;
    }

    if path == "/webhook/razorpay" || path == "/webhooks/razorpay" {
        return api::billing::handle_razorpay_webhook(req, env.clone()).await;
    }

    #[cfg(feature = "whatsapp")]
    if path == "/webhook/whatsapp" || path == "/webhooks/whatsapp" {
        return whatsapp::handle_webhook(req, env.clone()).await;
    }

    if let Some(key) = path.strip_prefix("/media/") {
        return if method == Method::Get || method == Method::Head {
            api::media::serve(env, key).await
        } else {
            helpers::json_error("method_not_allowed", "Method not allowed.", 405)
        };
    }

    if is_app_route(path) {
        return serve_shell(env, 200);
    }

    serve_shell(env, 404)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_routes_match_spa_paths() {
        assert!(is_app_route("/"));
        assert!(is_app_route("/login"));
        assert!(is_app_route("/app"));
        assert!(is_app_route("/app/inputs"));
        assert!(is_app_route("/app/issues/123"));
        assert!(!is_app_route("/api/bootstrap"));
        assert!(!is_app_route("/media/abc.png"));
        assert!(!is_app_route("/subscription/unsub/tok"));
    }
}

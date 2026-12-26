//! Authentication and authorization entrypoints (`/auth/*`).

pub mod oidc;
pub mod rbac;
pub mod session;

use worker::*;

pub use rbac::Principal;
pub use session::{require_csrf_header, resolve_principal};

/// Dispatch `/auth/*` routes.
pub async fn handle(req: Request, env: Env, path: &str, method: Method) -> Result<Response> {
    match (method, path) {
        (Method::Get, "/auth/login") => oidc::handle_login(req, env).await,
        (Method::Get, "/auth/callback") => oidc::handle_callback(req, env).await,
        (Method::Post, "/auth/logout") => oidc::handle_logout(req, env).await,
        (Method::Post, "/auth/dev-login") => oidc::handle_dev_login(req, env).await,
        _ => crate::helpers::json_error("not_found", "Unknown auth endpoint", 404),
    }
}

//! Authenticated REST API router (`/api/*`).

pub mod digests;
pub mod inputs;
pub mod issues;
pub mod media;
pub mod outputs;
pub mod people;

use worker::*;

use crate::auth::{require_csrf_header, resolve_principal, Principal};
use crate::db::count_query;
use crate::helpers::{app_name, is_dev_mode, json_error, json_response};

/// Route `/api/*` requests.
pub async fn handle(req: Request, env: Env, path: &str) -> Result<Response> {
    let method = req.method();

    if path == "/api/site-subscription" {
        return crate::signup::handle_site_subscription(req, env).await;
    }

    if path == "/api/bootstrap" && method == Method::Get {
        return handle_bootstrap(&req, &env).await;
    }

    if matches!(
        method,
        Method::Post | Method::Put | Method::Delete | Method::Patch
    ) {
        if let Some(resp) = require_csrf_header(&req) {
            return resp;
        }
    }

    let db = env.d1("DB")?;
    let Some(principal) = resolve_principal(&req, &db).await else {
        return json_error("unauthenticated", "Authentication required.", 401);
    };

    if path == "/api/inputs" {
        return match method {
            Method::Get => inputs::list(&db, &principal).await,
            Method::Post => inputs::create(req, &env, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(rest) = path.strip_prefix("/api/inputs/") {
        if let Some(id) = rest.strip_suffix("/test") {
            return if method == Method::Post {
                inputs::test_input(&env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if !rest.is_empty() && !rest.contains('/') {
            return match method {
                Method::Put => inputs::update(req, &env, &db, &principal, rest).await,
                Method::Delete => inputs::delete(&db, &principal, rest).await,
                _ => json_error("method_not_allowed", "Method not allowed.", 405),
            };
        }
    }

    if path == "/api/outputs" {
        return match method {
            Method::Get => outputs::list(&db, &principal).await,
            Method::Post => outputs::create(req, &env, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(id) = path.strip_prefix("/api/outputs/") {
        if !id.is_empty() && !id.contains('/') {
            return match method {
                Method::Put => outputs::update(req, &db, &principal, id).await,
                Method::Delete => outputs::delete(&db, &principal, id).await,
                _ => json_error("method_not_allowed", "Method not allowed.", 405),
            };
        }
    }

    if path == "/api/issues" {
        return match method {
            Method::Get => issues::list(&req, &db, &principal).await,
            Method::Post => issues::create(req, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(rest) = path.strip_prefix("/api/issues/") {
        if let Some(id) = rest.strip_suffix("/test-send") {
            return if method == Method::Post {
                issues::test_send(req, &env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if let Some(id) = rest.strip_suffix("/publish") {
            return if method == Method::Post {
                issues::publish(&env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if !rest.is_empty() && !rest.contains('/') {
            return match method {
                Method::Put => issues::update(req, &db, &principal, rest).await,
                Method::Delete => issues::delete(&db, &principal, rest).await,
                _ => json_error("method_not_allowed", "Method not allowed.", 405),
            };
        }
    }

    if path == "/api/digests" {
        return match method {
            Method::Get => digests::list(&db, &principal).await,
            Method::Post => digests::create(req, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(rest) = path.strip_prefix("/api/digests/") {
        if let Some(id) = rest.strip_suffix("/dry-run") {
            return if method == Method::Post {
                digests::dry_run(&env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if !rest.is_empty() && !rest.contains('/') {
            return match method {
                Method::Put => digests::update(req, &db, &principal, rest).await,
                Method::Delete => digests::delete(&db, &principal, rest).await,
                _ => json_error("method_not_allowed", "Method not allowed.", 405),
            };
        }
    }

    if path == "/api/people/subscribers" {
        return match method {
            Method::Get => people::list_subscribers(&req, &db, &principal).await,
            Method::Post => people::upsert_subscriber(req, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(id) = path.strip_prefix("/api/people/subscribers/") {
        if !id.is_empty() && !id.contains('/') {
            return if method == Method::Delete {
                people::delete_subscriber(&db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
    }

    if path == "/api/people/users" && method == Method::Get {
        return people::list_users(&db, &principal).await;
    }
    if let Some(rest) = path.strip_prefix("/api/people/users/") {
        if let Some(id) = rest.strip_suffix("/permissions") {
            return if method == Method::Put {
                people::update_user_permissions(req, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
    }

    if path == "/api/media" && method == Method::Post {
        return media::upload(req, &env, &principal).await;
    }

    json_error("not_found", "API endpoint not found.", 404)
}

async fn handle_bootstrap(req: &Request, env: &Env) -> Result<Response> {
    let app = app_name(env);
    let dev = is_dev_mode(env);
    let db = env.d1("DB")?;
    let principal: Option<Principal> = resolve_principal(req, &db).await;

    let Some(p) = principal else {
        return json_response(
            &serde_json::json!({
                "appName": app,
                "authenticated": false,
                "devMode": dev,
                "loginUrl": "/auth/login",
                "user": serde_json::Value::Null,
                "permissions": {
                    "inputReadIds": [],
                    "outputDraftIds": [],
                    "outputPublishIds": [],
                },
                "stats": {
                    "inputs": 0,
                    "outputs": 0,
                    "subscribers": 0,
                    "issues": 0,
                    "digests": 0,
                },
            }),
            200,
        );
    };

    let inputs = count_query(&db, "SELECT COUNT(*) AS cnt FROM inputs", &[]).await?;
    let outputs = count_query(&db, "SELECT COUNT(*) AS cnt FROM outputs", &[]).await?;
    let subscribers = count_query(&db, "SELECT COUNT(*) AS cnt FROM subscribers", &[]).await?;
    let issues = count_query(&db, "SELECT COUNT(*) AS cnt FROM issues", &[]).await?;
    let digests = count_query(&db, "SELECT COUNT(*) AS cnt FROM digests", &[]).await?;

    json_response(
        &serde_json::json!({
            "appName": app,
            "authenticated": true,
            "devMode": dev,
            "loginUrl": "/auth/login",
            "user": {
                "id": p.user.id,
                "email": p.user.email,
                "name": p.user.name,
                "role": p.user.role,
            },
            "permissions": p.permissions,
            "stats": {
                "inputs": inputs,
                "outputs": outputs,
                "subscribers": subscribers,
                "issues": issues,
                "digests": digests,
            },
        }),
        200,
    )
}

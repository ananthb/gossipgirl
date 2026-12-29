//! Authenticated REST API router (`/api/*`).

pub mod accounts;
pub mod billing;
pub mod digests;
pub mod import;
pub mod inputs;
pub mod issues;
pub mod media;
pub mod orgs;
pub mod outputs;
pub mod people;

use worker::*;

use crate::auth::{require_csrf_header, resolve_principal, Principal};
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

    if path == "/api/orgs" {
        return match method {
            Method::Get => orgs::list(&principal).await,
            Method::Post => orgs::create(req, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(rest) = path.strip_prefix("/api/orgs/") {
        if let Some(id) = rest.strip_suffix("/billing") {
            return if method == Method::Get {
                billing::get_billing(&env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if let Some(id) = rest.strip_suffix("/billing/order") {
            return if method == Method::Post {
                billing::create_order(req, &env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if let Some(id) = rest.strip_suffix("/billing/verify") {
            return if method == Method::Post {
                billing::verify_payment(req, &env, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if !rest.is_empty() && !rest.contains('/') {
            return match method {
                Method::Put => orgs::update(req, &db, &principal, rest).await,
                _ => json_error("method_not_allowed", "Method not allowed.", 405),
            };
        }
    }

    if path == "/api/inputs" {
        return match method {
            Method::Get => inputs::list(&req, &db, &principal).await,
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

    if path == "/api/accounts" {
        return match method {
            Method::Get => accounts::list(&req, &db, &principal).await,
            Method::Post => accounts::create(req, &env, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(id) = path.strip_prefix("/api/accounts/") {
        if !id.is_empty() && !id.contains('/') {
            return match method {
                Method::Put => accounts::update(req, &env, &db, &principal, id).await,
                Method::Delete => accounts::delete(&db, &principal, id).await,
                _ => json_error("method_not_allowed", "Method not allowed.", 405),
            };
        }
    }

    #[cfg(feature = "whatsapp")]
    if path == "/api/whatsapp/signup-config" && method == Method::Get {
        return crate::whatsapp::handle_signup_config(&req, &env, &db, &principal).await;
    }
    #[cfg(feature = "whatsapp")]
    if path == "/api/whatsapp/signup/callback" && method == Method::Post {
        return crate::whatsapp::handle_signup_callback(req, &env, &db, &principal).await;
    }

    if path == "/api/instagram/oauth/start" && method == Method::Get {
        return crate::instagram::handle_oauth_start(&req, &env, &db, &principal).await;
    }
    if path == "/api/instagram/oauth/callback" && method == Method::Get {
        return crate::instagram::handle_oauth_callback(&req, &env, &db, &principal).await;
    }

    if path == "/api/outputs" {
        return match method {
            Method::Get => outputs::list(&req, &db, &principal).await,
            Method::Post => outputs::create(req, &env, &db, &principal).await,
            _ => json_error("method_not_allowed", "Method not allowed.", 405),
        };
    }
    if let Some(rest) = path.strip_prefix("/api/outputs/") {
        if let Some(id) = rest.strip_suffix("/accounts") {
            return if method == Method::Put {
                accounts::set_output_accounts(req, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if let Some(id) = rest.strip_suffix("/branding") {
            return if method == Method::Put {
                outputs::update_branding(req, &db, &principal, id).await
            } else {
                json_error("method_not_allowed", "Method not allowed.", 405)
            };
        }
        if !rest.is_empty() && !rest.contains('/') {
            return match method {
                Method::Put => outputs::update(req, &db, &principal, rest).await,
                Method::Delete => outputs::delete(&db, &principal, rest).await,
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
            Method::Get => digests::list(&req, &db, &principal).await,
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
        if let Some((subscriber, output)) = id.split_once("/subscriptions/") {
            if !subscriber.is_empty()
                && !subscriber.contains('/')
                && !output.is_empty()
                && !output.contains('/')
            {
                return if method == Method::Delete {
                    people::unsubscribe(&db, &principal, subscriber, output).await
                } else {
                    json_error("method_not_allowed", "Method not allowed.", 405)
                };
            }
        }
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

    if path == "/api/import/listmonk" && method == Method::Post {
        return import::import_listmonk(req, &db, &principal).await;
    }

    json_error("not_found", "API endpoint not found.", 404)
}

async fn handle_bootstrap(req: &Request, env: &Env) -> Result<Response> {
    let app = app_name(env);
    let dev = is_dev_mode(env);
    let support_email = env
        .var("SUPPORT_EMAIL")
        .map(|v| v.to_string().trim().to_string())
        .unwrap_or_default();
    let operator_name = env
        .var("OPERATOR_NAME")
        .map(|v| v.to_string().trim().to_string())
        .unwrap_or_default();
    let operator_url = env
        .var("OPERATOR_URL")
        .map(|v| v.to_string().trim().to_string())
        .unwrap_or_default();
    let db = env.d1("DB")?;
    let principal: Option<Principal> = resolve_principal(req, &db).await;

    let Some(p) = principal else {
        return json_response(
            &serde_json::json!({
                "appName": app,
                "supportEmail": support_email,
                "operatorName": operator_name,
                "operatorUrl": operator_url,
                "authenticated": false,
                "devMode": dev,
                "whatsappEnabled": cfg!(feature = "whatsapp"),
                "billingEnabled": billing::billing_enabled(env),
                "loginUrl": "/auth/login",
                "orgs": [],
                "user": serde_json::Value::Null,
                "permissions": {
                    "orgAdminIds": [],
                    "orgBillingIds": [],
                    "inputReadIds": [],
                    "outputDraftIds": [],
                    "outputPublishIds": [],
                    "subscriberManageIds": [],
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

    let org_filter = crate::db::query_param(req, "orgId").unwrap_or_default();
    let counts = db.prepare(
        "SELECT
          (SELECT COUNT(*) FROM inputs i WHERE (?2 = '' OR i.org_id = ?2) AND (EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = i.org_id AND op.can_admin = 1)
              OR EXISTS (SELECT 1 FROM input_permissions p WHERE p.user_id = ?1 AND p.input_id = i.id AND p.can_read = 1))) AS inputs,
          (SELECT COUNT(*) FROM outputs o WHERE (?2 = '' OR o.org_id = ?2) AND (EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = o.org_id AND op.can_admin = 1)
              OR EXISTS (SELECT 1 FROM output_permissions p WHERE p.user_id = ?1 AND p.output_id = o.id
              AND (p.can_draft OR p.can_publish OR p.can_manage_subscribers)))) AS outputs,
          (SELECT COUNT(*) FROM subscribers s WHERE (?2 = '' OR s.org_id = ?2) AND (EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = s.org_id AND op.can_admin = 1)
              OR EXISTS (SELECT 1 FROM endpoint_subscriptions sub
              JOIN output_permissions p ON p.output_id = sub.output_id
              WHERE sub.subscriber_id = s.id AND p.user_id = ?1 AND p.can_manage_subscribers))) AS subscribers,
          (SELECT COUNT(*) FROM issues i WHERE (?2 = '' OR i.org_id = ?2) AND (EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = i.org_id AND op.can_admin = 1)
              OR (EXISTS (SELECT 1 FROM issue_outputs io WHERE io.issue_id = i.id) AND NOT EXISTS (SELECT 1 FROM issue_outputs io
              WHERE io.issue_id = i.id AND NOT EXISTS (SELECT 1 FROM output_permissions p
              WHERE p.user_id = ?1 AND p.output_id = io.output_id AND (p.can_draft OR p.can_publish)))))) AS issues,
          (SELECT COUNT(*) FROM digests d WHERE (?2 = '' OR d.org_id = ?2) AND (EXISTS (SELECT 1 FROM org_permissions op WHERE op.user_id = ?1 AND op.org_id = d.org_id AND op.can_admin = 1)
              OR (EXISTS (SELECT 1 FROM digest_outputs dest WHERE dest.digest_id = d.id)
         AND NOT EXISTS (SELECT 1 FROM json_each(d.input_ids_json) feed WHERE NOT EXISTS (
             SELECT 1 FROM input_permissions p WHERE p.user_id = ?1 AND p.input_id = feed.value AND p.can_read))
         AND NOT EXISTS (SELECT 1 FROM digest_outputs dest
              WHERE dest.digest_id = d.id AND NOT EXISTS (SELECT 1 FROM output_permissions p
              WHERE p.user_id = ?1 AND p.output_id = dest.output_id AND (p.can_draft OR p.can_publish)))))) AS digests",
    )
    .bind(&[p.user.id.clone().into(), org_filter.into()])?
    .first::<serde_json::Value>(None).await?
    .ok_or_else(|| Error::from("Missing dashboard counts"))?;

    json_response(
        &serde_json::json!({
            "appName": app,
            "supportEmail": support_email,
            "operatorName": operator_name,
            "operatorUrl": operator_url,
            "authenticated": true,
            "devMode": dev,
            "whatsappEnabled": cfg!(feature = "whatsapp"),
            "billingEnabled": billing::billing_enabled(env),
            "loginUrl": "/auth/login",
            "orgs": p.orgs,
            "user": {
                "id": p.user.id,
                "email": p.user.email,
                "name": p.user.name,
                "isAdmin": p.is_any_org_admin(),
            },
            "permissions": p.permissions,
            "stats": counts,
        }),
        200,
    )
}

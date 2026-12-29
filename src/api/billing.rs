//! Prepaid credit billing (`1,000 credits = $1 USD / 100 INR`) and Razorpay Orders/Webhook.

use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use worker::*;

use crate::auth::Principal;
use crate::db::{js_i64, row_bool, row_i64, row_str};
use crate::helpers::{env_opt, generate_id, json_error, json_response, now_iso, secret_async};

pub const CREDITS_PER_PACK: i64 = 1_000;
pub const MIN_CREDITS: i64 = 1_000;
pub const MAX_CREDITS: i64 = 1_000_000;
/// $1.00 USD = 100 cents per 1,000 credits.
pub const USD_CENTS_PER_PACK: i64 = 100;
/// 100 INR = 10,000 paise per 1,000 credits.
pub const INR_PAISE_PER_PACK: i64 = 10_000;

const RAZORPAY_API: &str = "https://api.razorpay.com/v1";

pub fn billing_enabled(env: &Env) -> bool {
    env_opt(env, "BILLING_ENABLED").as_deref() == Some("1")
}

/// Compute the smallest currency unit (USD cents or INR paise) for `credits`.
pub fn compute_order_amount(
    credits: i64,
    currency: &str,
) -> std::result::Result<i64, &'static str> {
    if !(MIN_CREDITS..=MAX_CREDITS).contains(&credits) || credits % CREDITS_PER_PACK != 0 {
        return Err("Credits must be a multiple of 1,000 between 1,000 and 1,000,000.");
    }
    let packs = credits / CREDITS_PER_PACK;
    match currency {
        "USD" => Ok(packs * USD_CENTS_PER_PACK),
        "INR" => Ok(packs * INR_PAISE_PER_PACK),
        _ => Err("Currency must be USD or INR."),
    }
}

/// Verify an HMAC-SHA256 hex signature in constant time (used for both Razorpay Checkout & Webhook).
pub fn verify_hmac_sha256_hex(payload: &str, signature: &str, secret: &str) -> bool {
    if secret.is_empty() || signature.is_empty() {
        return false;
    }
    type HmacSha256 = Hmac<Sha256>;
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(payload.as_bytes());
    let expected: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    expected.as_bytes().ct_eq(signature.as_bytes()).into()
}

/// Estimate total billable deliveries for an issue (direct recipients + broadcast accounts).
pub async fn estimate_issue_deliveries(db: &D1Database, issue_id: &str) -> Result<i64> {
    let direct = crate::db::count_query(
        db,
        "SELECT COUNT(DISTINCT ep.id) AS cnt
         FROM issue_outputs target
         JOIN output_accounts oa ON oa.output_id = target.output_id
         JOIN accounts a ON a.id = oa.account_id AND a.enabled = 1 AND a.delivery_mode = 'direct'
         JOIN endpoint_subscriptions es ON es.output_id = target.output_id AND es.status = 'confirmed'
         JOIN subscriber_endpoints ep ON ep.id = es.endpoint_id AND ep.channel = a.channel AND ep.status = 'active'
         JOIN subscribers s ON s.id = ep.subscriber_id AND s.status = 'enabled'
         WHERE target.issue_id = ?",
        &[issue_id.into()],
    )
    .await?;
    let broadcast = crate::db::count_query(
        db,
        "SELECT COUNT(DISTINCT a.id) AS cnt
         FROM issue_outputs target
         JOIN output_accounts oa ON oa.output_id = target.output_id
         JOIN accounts a ON a.id = oa.account_id AND a.enabled = 1 AND a.delivery_mode = 'broadcast'
         WHERE target.issue_id = ?",
        &[issue_id.into()],
    )
    .await?;
    Ok(direct + broadcast)
}

/// Preflight check before publishing a campaign: returns `Ok(Ok(()))` if allowed,
/// or `Ok(Err((needed, available)))` if insufficient credits.
pub async fn check_org_can_publish(
    env: &Env,
    db: &D1Database,
    org_id: &str,
    recipient_count: i64,
) -> Result<std::result::Result<(), (i64, i64)>> {
    if !billing_enabled(env) || recipient_count <= 0 {
        return Ok(Ok(()));
    }
    let row = db
        .prepare("SELECT credits_balance, billing_exempt FROM orgs WHERE id = ?")
        .bind(&[org_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(row) = row else {
        return Ok(Err((recipient_count, 0)));
    };
    if row_bool(&row, "billing_exempt") {
        return Ok(Ok(()));
    }
    let balance = row_i64(&row, "credits_balance");
    if balance < recipient_count {
        Ok(Err((recipient_count, balance)))
    } else {
        Ok(Ok(()))
    }
}

/// Deduct 1 credit for a successfully dispatched delivery (idempotent via `deliveries.charged`).
pub async fn charge_delivery_credit(
    env: &Env,
    db: &D1Database,
    org_id: &str,
    delivery_id: &str,
) -> Result<()> {
    if !billing_enabled(env) || org_id.is_empty() {
        return Ok(());
    }
    let row = db
        .prepare("SELECT billing_exempt FROM orgs WHERE id = ?")
        .bind(&[org_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    if row.as_ref().is_some_and(|r| row_bool(r, "billing_exempt")) {
        return Ok(());
    }
    let now = now_iso();
    let ledger_id = generate_id();
    db.batch(vec![
        db.prepare("UPDATE deliveries SET charged = 1 WHERE id = ? AND charged = 0")
            .bind(&[delivery_id.into()])?,
        db.prepare(
            "UPDATE orgs SET credits_balance = MAX(0, credits_balance - 1), updated_at = ?
             WHERE id = ? AND changes() > 0",
        )
        .bind(&[now.as_str().into(), org_id.into()])?,
        db.prepare(
            "INSERT INTO credit_ledger (id, org_id, delta, reason, ref_id, created_at)
             SELECT ?, ?, -1, 'delivery', ?, ? WHERE changes() > 0",
        )
        .bind(&[
            ledger_id.into(),
            org_id.into(),
            delivery_id.into(),
            now.into(),
        ])?,
    ])
    .await?;
    Ok(())
}

/// Record a captured Razorpay payment and credit the org idempotently.
async fn record_captured_payment(
    db: &D1Database,
    org_id: &str,
    payment_id: &str,
    order_id: &str,
    amount: i64,
    credits: i64,
    currency: &str,
) -> Result<bool> {
    if org_id.is_empty() || payment_id.is_empty() || credits <= 0 {
        return Ok(false);
    }
    let now = now_iso();
    let row_id = generate_id();
    let ledger_id = generate_id();
    let results = db
        .batch(vec![
            db.prepare(
                "INSERT OR IGNORE INTO payments (
                    id, org_id, razorpay_payment_id, razorpay_order_id, amount, credits, currency, status, created_at
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, 'captured', ?)",
            )
            .bind(&[
                row_id.into(),
                org_id.into(),
                payment_id.into(),
                order_id.into(),
                js_i64(amount),
                js_i64(credits),
                currency.into(),
                now.as_str().into(),
            ])?,
            db.prepare(
                "UPDATE orgs SET credits_balance = credits_balance + ?, updated_at = ?
                 WHERE id = ? AND changes() > 0",
            )
            .bind(&[js_i64(credits), now.as_str().into(), org_id.into()])?,
            db.prepare(
                "INSERT INTO credit_ledger (id, org_id, delta, reason, ref_id, created_at)
                 SELECT ?, ?, ?, 'razorpay_topup', ?, ? WHERE changes() > 0",
            )
            .bind(&[
                ledger_id.into(),
                org_id.into(),
                js_i64(credits),
                payment_id.into(),
                now.into(),
            ])?,
        ])
        .await?;
    Ok(results[0].meta()?.and_then(|m| m.changes) == Some(1))
}

/// `GET /api/orgs/:id/billing`: org balance, pricing, and recent payments.
pub async fn get_billing(
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    org_id: &str,
) -> Result<Response> {
    if let Err(e) = principal.require_org_billing(org_id) {
        return e.into_response();
    }
    let org = db
        .prepare("SELECT id, name, slug, currency, credits_balance, billing_exempt FROM orgs WHERE id = ?")
        .bind(&[org_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(org) = org else {
        return json_error("not_found", "Org not found.", 404);
    };
    let payments = db
        .prepare(
            "SELECT id, razorpay_payment_id, razorpay_order_id, amount, credits, currency, status, created_at
             FROM payments WHERE org_id = ? ORDER BY created_at DESC LIMIT 25",
        )
        .bind(&[org_id.into()])?
        .all()
        .await?
        .results::<serde_json::Value>()?;
    let key_id = env_opt(env, "RAZORPAY_KEY_ID");
    json_response(
        &serde_json::json!({
            "orgId": row_str(&org, "id"),
            "name": row_str(&org, "name"),
            "currency": row_str(&org, "currency"),
            "creditsBalance": row_i64(&org, "credits_balance"),
            "billingExempt": row_bool(&org, "billing_exempt"),
            "billingEnabled": billing_enabled(env),
            "razorpayKeyId": key_id,
            "pricing": {
                "creditsPerPack": CREDITS_PER_PACK,
                "minCredits": MIN_CREDITS,
                "maxCredits": MAX_CREDITS,
                "usdCentsPerPack": USD_CENTS_PER_PACK,
                "inrPaisePerPack": INR_PAISE_PER_PACK,
            },
            "payments": payments,
        }),
        200,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateOrderBody {
    credits: i64,
    #[serde(default)]
    currency: Option<String>,
}

/// `POST /api/orgs/:id/billing/order`: create a Razorpay Order for prepaid credits.
pub async fn create_order(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    org_id: &str,
) -> Result<Response> {
    if let Err(e) = principal.require_org_billing(org_id) {
        return e.into_response();
    }
    let body: CreateOrderBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid order payload: {e}"), 400),
    };
    let org = db
        .prepare("SELECT currency FROM orgs WHERE id = ?")
        .bind(&[org_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(org) = org else {
        return json_error("not_found", "Org not found.", 404);
    };
    let currency = body
        .currency
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s == "USD" || s == "INR")
        .unwrap_or_else(|| row_str(&org, "currency"));
    let amount = match compute_order_amount(body.credits, &currency) {
        Ok(a) => a,
        Err(msg) => return json_error("invalid_credits", msg, 400),
    };

    let Some(key_id) = env_opt(env, "RAZORPAY_KEY_ID") else {
        return json_error("billing_unconfigured", "Razorpay is not configured.", 503);
    };
    let Some(key_secret) = secret_async(env, "RAZORPAY_KEY_SECRET").await else {
        return json_error(
            "billing_unconfigured",
            "Razorpay secret is not configured.",
            503,
        );
    };

    let receipt = format!("gg_{}", &generate_id()[..12]);
    let payload = serde_json::json!({
        "amount": amount,
        "currency": currency,
        "receipt": receipt,
        "notes": {
            "org_id": org_id,
            "credits": body.credits.to_string(),
        }
    });
    let auth = base64::engine::general_purpose::STANDARD.encode(format!("{key_id}:{key_secret}"));
    let headers = Headers::new();
    headers.set("Authorization", &format!("Basic {auth}"))?;
    headers.set("Content-Type", "application/json")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(wasm_bindgen::JsValue::from_str(&payload.to_string())));
    let rreq = Request::new_with_init(&format!("{RAZORPAY_API}/orders"), &init)?;
    let mut resp = Fetch::Request(rreq).send().await?;
    if resp.status_code() >= 400 {
        let err = resp.text().await.unwrap_or_default();
        return json_error(
            "razorpay_error",
            &format!(
                "Razorpay order creation failed: {}",
                &err[..err.len().min(200)]
            ),
            502,
        );
    }
    let order: serde_json::Value = resp.json().await?;
    let order_id = order
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if order_id.is_empty() {
        return json_error(
            "razorpay_error",
            "Razorpay order creation returned no order ID.",
            502,
        );
    }
    let now = now_iso();
    db.prepare(
        "INSERT INTO billing_orders (order_id, org_id, credits, currency, amount, status, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, 'created', ?, ?)",
    )
    .bind(&[
        order_id.into(),
        org_id.into(),
        js_i64(body.credits),
        currency.as_str().into(),
        js_i64(amount),
        now.as_str().into(),
        now.as_str().into(),
    ])?
    .run()
    .await?;
    json_response(
        &serde_json::json!({
            "orderId": order_id,
            "amount": amount,
            "currency": currency,
            "credits": body.credits,
            "keyId": key_id,
        }),
        201,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerifyPaymentBody {
    razorpay_order_id: String,
    razorpay_payment_id: String,
    razorpay_signature: String,
    #[serde(default)]
    #[allow(dead_code)]
    credits: Option<i64>,
    #[serde(default)]
    #[allow(dead_code)]
    currency: Option<String>,
}

/// `POST /api/orgs/:id/billing/verify`: verify Razorpay Checkout signature and credit org.
pub async fn verify_payment(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    org_id: &str,
) -> Result<Response> {
    if let Err(e) = principal.require_org_billing(org_id) {
        return e.into_response();
    }
    let body: VerifyPaymentBody = match req.json().await {
        Ok(b) => b,
        Err(e) => return json_error("invalid_body", &format!("Invalid verify payload: {e}"), 400),
    };
    let order_id = body.razorpay_order_id.trim();
    let payment_id = body.razorpay_payment_id.trim();
    let signature = body.razorpay_signature.trim();
    if order_id.is_empty() || payment_id.is_empty() || signature.is_empty() {
        return json_error(
            "invalid_body",
            "Order ID, payment ID, and signature are required.",
            400,
        );
    }
    let Some(key_secret) = secret_async(env, "RAZORPAY_KEY_SECRET").await else {
        return json_error(
            "billing_unconfigured",
            "Razorpay secret is not configured.",
            503,
        );
    };
    let signed_payload = format!("{order_id}|{payment_id}");
    if !verify_hmac_sha256_hex(&signed_payload, signature, &key_secret) {
        return json_error(
            "invalid_signature",
            "Payment signature verification failed.",
            400,
        );
    }
    let order_row = db
        .prepare("SELECT credits, currency, amount FROM billing_orders WHERE order_id = ? AND org_id = ?")
        .bind(&[order_id.into(), org_id.into()])?
        .first::<serde_json::Value>(None)
        .await?;
    let Some(order_row) = order_row else {
        return json_error(
            "order_not_found",
            "No matching billing order was found for this organization.",
            404,
        );
    };
    let credits = row_i64(&order_row, "credits");
    let currency = row_str(&order_row, "currency");
    let amount = row_i64(&order_row, "amount");
    let credited =
        record_captured_payment(db, org_id, payment_id, order_id, amount, credits, &currency)
            .await?;
    let now = now_iso();
    let _ = db
        .prepare("UPDATE billing_orders SET status = 'captured', updated_at = ? WHERE order_id = ?")
        .bind(&[now.into(), order_id.into()])?
        .run()
        .await;
    json_response(
        &serde_json::json!({ "ok": true, "credited": credited }),
        200,
    )
}

/// `POST /webhook/razorpay`: authoritative HMAC-SHA256 webhook for `payment.captured`.
pub async fn handle_razorpay_webhook(mut req: Request, env: Env) -> Result<Response> {
    if req.method() != Method::Post {
        return json_error("method_not_allowed", "Method not allowed.", 405);
    }
    let webhook_secret = secret_async(&env, "RAZORPAY_WEBHOOK_SECRET")
        .await
        .unwrap_or_default();
    if webhook_secret.is_empty() {
        return json_error(
            "webhook_unconfigured",
            "RAZORPAY_WEBHOOK_SECRET is not configured.",
            503,
        );
    }
    let sig = req
        .headers()
        .get("X-Razorpay-Signature")
        .ok()
        .flatten()
        .unwrap_or_default();
    let body = req.text().await.unwrap_or_default();
    if !verify_hmac_sha256_hex(&body, &sig, &webhook_secret) {
        return json_error("invalid_signature", "Invalid webhook signature.", 401);
    }

    let event: serde_json::Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return json_error("invalid_body", "Invalid webhook JSON.", 400),
    };
    if event.get("event").and_then(|v| v.as_str()) != Some("payment.captured") {
        return json_response(&serde_json::json!({ "ok": true, "ignored": true }), 200);
    }
    let entity = &event["payload"]["payment"]["entity"];
    let payment_id = entity.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let order_id = entity
        .get("order_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let amount = entity.get("amount").and_then(|v| v.as_i64()).unwrap_or(0);
    let currency = entity
        .get("currency")
        .and_then(|v| v.as_str())
        .unwrap_or("USD")
        .to_ascii_uppercase();
    let org_id = entity["notes"]
        .get("org_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let credits = entity["notes"]
        .get("credits")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| v.as_i64())
        })
        .unwrap_or(0);

    if let Ok(expected_amount) = compute_order_amount(credits, &currency) {
        if amount == expected_amount && !org_id.is_empty() {
            let db = env.d1("DB")?;
            let _ = record_captured_payment(
                &db, org_id, payment_id, order_id, amount, credits, &currency,
            )
            .await?;
        }
    }
    json_response(&serde_json::json!({ "ok": true }), 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_matches_1000_credits_for_1_usd_or_100_inr() {
        assert_eq!(compute_order_amount(1_000, "USD"), Ok(100));
        assert_eq!(compute_order_amount(5_000, "USD"), Ok(500));
        assert_eq!(compute_order_amount(1_000, "INR"), Ok(10_000));
        assert_eq!(compute_order_amount(10_000, "INR"), Ok(100_000));
        assert!(compute_order_amount(500, "USD").is_err());
        assert!(compute_order_amount(1_500, "INR").is_err());
        assert!(compute_order_amount(1_000, "EUR").is_err());
    }

    #[test]
    fn hmac_sha256_verifies_known_razorpay_vector() {
        let body = r#"{"event":"payment.captured"}"#;
        let sig = "4f463a57dd128675850163391f0311888616d57bccca75c774c9cdb28134f851";
        assert!(verify_hmac_sha256_hex(body, sig, "whsec_test"));
        assert!(!verify_hmac_sha256_hex(body, sig, "wrong"));
        assert!(!verify_hmac_sha256_hex(body, "", "whsec_test"));
    }
}

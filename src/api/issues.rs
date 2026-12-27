//! Newsletter issues CRUD, test-send, and publish fan-out (`/api/issues`).

use serde::Deserialize;
use worker::*;

use crate::auth::Principal;
use crate::db::{
    count_query, js_opt_str, lists_single_org, output_ids, query_param, row_i64, row_opt_str,
    row_str, target_statements, Destinations,
};
use crate::email::render::{
    markdown_to_html, wrap_html_branded, wrap_text, EmailBranding, EmailFooter,
};
use crate::email::{format_from, send_via_email_account, OutboundEmail};
use crate::helpers::{
    app_name, env_opt, generate_id, json_error, json_response, normalize_email, now_iso,
    public_base_url,
};
use crate::queue::send::enqueue_issue_deliveries;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueVariantWrite {
    channel: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body_markdown: String,
    #[serde(default)]
    body_text: String,
    #[serde(default)]
    template_name: Option<String>,
    #[serde(default)]
    template_lang: Option<String>,
    #[serde(default)]
    template_params: Vec<String>,
    #[serde(default)]
    button_url_param: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueWriteBody {
    #[serde(flatten)]
    destinations: Destinations,
    subject: String,
    #[serde(default)]
    body_markdown: String,
    #[serde(default)]
    body_html: Option<String>,
    #[serde(default)]
    variants: Vec<IssueVariantWrite>,
}

#[derive(Deserialize)]
struct TestSendBody {
    #[serde(default)]
    to: Option<String>,
}

const ISSUE_QUERY: &str = "SELECT i.*, \
    (SELECT json_group_array(output_id) FROM issue_outputs WHERE issue_id = i.id) AS output_ids_json, \
    (SELECT json_group_array(json_object(\
        'channel', v.channel, 'subject', v.subject, 'bodyMarkdown', v.body_markdown, \
        'bodyText', v.body_text, 'templateName', v.template_name, 'templateLang', v.template_lang, \
        'templateParams', json(v.template_params_json), 'buttonUrlParam', v.button_url_param)) \
     FROM issue_variants v WHERE v.issue_id = i.id) AS variants_json \
    FROM issues i";

async fn get_issue(db: &D1Database, id: &str) -> Result<Option<serde_json::Value>> {
    db.prepare(format!("{ISSUE_QUERY} WHERE i.id = ?"))
        .bind(&[id.into()])?
        .first(None)
        .await
}

fn row_to_json(row: &serde_json::Value) -> Result<serde_json::Value> {
    let variants: serde_json::Value = row_opt_str(row, "variants_json")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!([]));
    Ok(serde_json::json!({
        "outputIds": output_ids(row)?,
        "id": row_str(row, "id"),
        "orgId": row_str(row, "org_id"),
        "outputId": row_str(row, "output_id"),
        "digestId": row_opt_str(row, "digest_id"),
        "subject": row_str(row, "subject"),
        "bodyMarkdown": row_str(row, "body_markdown"),
        "bodyHtml": row_opt_str(row, "body_html"),
        "variants": variants,
        "status": row_str(row, "status"),
        "createdBy": row_opt_str(row, "created_by"),
        "totalCount": row_i64(row, "total_count"),
        "sentCount": row_i64(row, "sent_count"),
        "failedCount": row_i64(row, "failed_count"),
        "sentAt": row_opt_str(row, "sent_at"),
        "createdAt": row_str(row, "created_at"),
        "updatedAt": row_str(row, "updated_at"),
    }))
}

pub async fn list(req: &Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    let org_filter = query_param(req, "orgId");
    let url = req.url()?;
    let mut filter_output = None;
    let mut filter_status = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "outputId" => filter_output = Some(v.to_string()),
            "status" => filter_status = Some(v.to_string()),
            _ => {}
        }
    }

    let rows = db
        .prepare(format!("{ISSUE_QUERY} ORDER BY i.created_at DESC"))
        .all()
        .await?
        .results::<serde_json::Value>()?;

    let mut issues = Vec::new();
    for row in &rows {
        let org_id = row_str(row, "org_id");
        if org_filter.as_deref().is_some_and(|f| f != org_id) {
            continue;
        }
        let ids = output_ids(row)?;
        if !ids.iter().all(|id| principal.can_draft_output(id, &org_id)) {
            continue;
        }
        if filter_output
            .as_ref()
            .is_some_and(|id| !id.is_empty() && !ids.contains(id))
        {
            continue;
        }
        if filter_status
            .as_ref()
            .is_some_and(|status| !status.is_empty() && row_str(row, "status") != *status)
        {
            continue;
        }
        issues.push(row_to_json(row)?);
        if issues.len() == 200 {
            break;
        }
    }

    json_response(&serde_json::json!({ "issues": issues }), 200)
}

pub async fn create(req: Request, db: &D1Database, principal: &Principal) -> Result<Response> {
    save(req, db, principal, None).await
}

pub async fn update(
    req: Request,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let Some(existing) = get_issue(db, id).await? else {
        return json_error("not_found", "Campaign not found.", 404);
    };
    let org_id = row_str(&existing, "org_id");
    for oid in output_ids(&existing)? {
        if let Err(e) = principal.require_output_draft(&oid, &org_id) {
            return e.into_response();
        }
    }
    if row_str(&existing, "status") != "draft" {
        return json_error("issue_locked", "Only draft campaigns can be edited.", 409);
    }
    save(req, db, principal, Some(existing)).await
}

async fn save(
    mut req: Request,
    db: &D1Database,
    principal: &Principal,
    existing: Option<serde_json::Value>,
) -> Result<Response> {
    let body: IssueWriteBody = match req.json().await {
        Ok(b) => b,
        Err(_) => return json_error("invalid_body", "Invalid campaign.", 400),
    };
    let ids = body.destinations.ids();
    if ids.is_empty() {
        return json_error("invalid_body", "Choose at least one mailing list.", 400);
    }
    let Some(org_id) = lists_single_org(db, &ids).await? else {
        return json_error(
            "invalid_lists",
            "All selected lists must exist and belong to the same org.",
            400,
        );
    };
    for oid in &ids {
        if let Err(e) = principal.require_output_draft(oid, &org_id) {
            return e.into_response();
        }
    }
    if body.subject.trim().is_empty() {
        return json_error("invalid_body", "Subject is required.", 400);
    }

    let now = now_iso();
    let id = existing
        .as_ref()
        .map(|r| row_str(r, "id"))
        .unwrap_or_else(generate_id);
    let mut bindings = vec![
        ids[0].clone().into(),
        body.subject.trim().into(),
        body.body_markdown.into(),
        js_opt_str(body.body_html.as_deref()),
        now.clone().into(),
        id.clone().into(),
    ];
    let statement = if let Some(row) = &existing {
        bindings.push(org_id.as_str().into());
        bindings.push(row_str(row, "updated_at").into());
        db.prepare("UPDATE issues SET output_id = ?, subject = ?, body_markdown = ?, body_html = ?, updated_at = ? WHERE id = ? AND org_id = ? AND status = 'draft' AND updated_at = ?")
    } else {
        bindings.push(org_id.as_str().into());
        bindings.push(principal.user.id.clone().into());
        bindings.push(now.into());
        db.prepare("INSERT INTO issues (output_id, subject, body_markdown, body_html, updated_at, id, org_id, created_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
    };
    let mut statements = vec![statement.bind(&bindings)?];
    statements.extend(target_statements(db, "issue_outputs", &id, &ids)?);
    for v in &body.variants {
        if crate::types::Channel::from_db(v.channel.trim()).is_none() {
            continue;
        }
        let params_json = serde_json::to_string(&v.template_params).unwrap_or_else(|_| "[]".into());
        statements.push(
            db.prepare(
                "INSERT INTO issue_variants (
                    issue_id, channel, subject, body_markdown, body_text,
                    template_name, template_lang, template_params_json, button_url_param,
                    created_at, updated_at
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(issue_id, channel) DO UPDATE SET
                    subject = excluded.subject,
                    body_markdown = excluded.body_markdown,
                    body_text = excluded.body_text,
                    template_name = excluded.template_name,
                    template_lang = excluded.template_lang,
                    template_params_json = excluded.template_params_json,
                    button_url_param = excluded.button_url_param,
                    updated_at = excluded.updated_at",
            )
            .bind(&[
                id.as_str().into(),
                v.channel.trim().into(),
                v.subject.trim().into(),
                v.body_markdown.as_str().into(),
                v.body_text.as_str().into(),
                js_opt_str(v.template_name.as_deref()),
                js_opt_str(v.template_lang.as_deref()),
                params_json.into(),
                js_opt_str(v.button_url_param.as_deref()),
                now_iso().into(),
                now_iso().into(),
            ])?,
        );
    }
    let result = db.batch(statements).await?;
    if result[0].meta()?.and_then(|meta| meta.changes) != Some(1) {
        return json_error(
            "issue_locked",
            "The campaign changed. Reload it before editing.",
            409,
        );
    }
    let row = get_issue(db, &id)
        .await?
        .ok_or_else(|| Error::from("Campaign not found"))?;
    json_response(
        &row_to_json(&row)?,
        if existing.is_some() { 200 } else { 201 },
    )
}

pub async fn delete(db: &D1Database, principal: &Principal, id: &str) -> Result<Response> {
    let existing = get_issue(db, id).await?;
    let Some(existing) = existing else {
        return json_error("not_found", "Campaign not found.", 404);
    };
    let org_id = row_str(&existing, "org_id");
    for output in output_ids(&existing)? {
        if let Err(e) = principal.require_output_draft(&output, &org_id) {
            return e.into_response();
        }
    }
    if row_str(&existing, "status") == "sending" {
        return json_error(
            "issue_locked",
            "You cannot delete a campaign while it is sending.",
            409,
        );
    }

    let result = db
        .prepare("DELETE FROM issues WHERE id = ? AND status != 'sending' AND updated_at = ?")
        .bind(&[id.into(), row_str(&existing, "updated_at").into()])?
        .run()
        .await?;
    if result.meta()?.and_then(|meta| meta.changes) != Some(1) {
        return json_error(
            "issue_locked",
            "The campaign changed. Reload it before deleting.",
            409,
        );
    }
    json_response(&serde_json::json!({ "ok": true }), 200)
}

pub async fn test_send(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let issue = get_issue(db, id).await?;
    let Some(issue) = issue else {
        return json_error("not_found", "Campaign not found.", 404);
    };
    let org_id = row_str(&issue, "org_id");
    for output in output_ids(&issue)? {
        if let Err(e) = principal.require_output_draft(&output, &org_id) {
            return e.into_response();
        }
    }

    let payload = req
        .json::<TestSendBody>()
        .await
        .unwrap_or(TestSendBody { to: None });
    let to_raw = payload
        .to
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&principal.user.email);
    let Some(to) = normalize_email(to_raw) else {
        return json_error("invalid_email", "Invalid test recipient email.", 400);
    };

    let output_id = row_str(&issue, "output_id");
    let output = db
        .prepare(
            "SELECT o.name, o.from_name, o.from_email, o.reply_to, o.branding_json,
                    a.provider AS acct_provider, a.config_json AS acct_config, a.secret_encrypted AS acct_secret
             FROM outputs o
             LEFT JOIN output_accounts oa ON oa.output_id = o.id AND oa.channel = 'email'
             LEFT JOIN accounts a ON a.id = oa.account_id AND a.enabled = 1
             WHERE o.id = ?
             LIMIT 1",
        )
        .bind(&[output_id.into()])?
        .first::<serde_json::Value>(None)
        .await?
        .ok_or_else(|| Error::from("Subscriber list not found"))?;

    let subject = format!("[TEST] {}", row_str(&issue, "subject"));
    let body_md = row_str(&issue, "body_markdown");
    let inner_html = row_opt_str(&issue, "body_html")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| markdown_to_html(&body_md));
    let list_name = row_str(&output, "name");
    let from_name = row_str(&output, "from_name");
    let preview_url = format!(
        "{}/subscription/manage/preview",
        public_base_url(env, Some(&req))
    );
    let footer = EmailFooter {
        list_name: &list_name,
        unsubscribe_url: Some(&preview_url),
        manage_url: Some(&preview_url),
    };
    let fallback_brand = if from_name.trim().is_empty() {
        app_name(env)
    } else {
        from_name.clone()
    };
    let logo = env_opt(env, "LOGO_URL");
    let branding = EmailBranding::from_json(
        row_opt_str(&output, "branding_json").as_deref(),
        &fallback_brand,
        logo.as_deref(),
    );

    let outbound = OutboundEmail {
        from: format_from(&from_name, &row_str(&output, "from_email"))?,
        to: to.clone(),
        subject,
        text: Some(wrap_text(&body_md, &footer)),
        html: Some(wrap_html_branded(
            &row_str(&issue, "subject"),
            &branding,
            &inner_html,
            &footer,
        )),
        reply_to: row_opt_str(&output, "reply_to").filter(|s| !s.trim().is_empty()),
        headers: vec![("X-GossipGirl-Test".to_string(), "1".to_string())],
    };

    let acct_cfg: serde_json::Value = row_opt_str(&output, "acct_config")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    send_via_email_account(
        env,
        row_opt_str(&output, "acct_provider").as_deref(),
        &acct_cfg,
        row_opt_str(&output, "acct_secret").as_deref(),
        &outbound,
    )
    .await?;
    json_response(&serde_json::json!({ "ok": true, "to": to }), 200)
}

pub async fn publish(
    env: &Env,
    db: &D1Database,
    principal: &Principal,
    id: &str,
) -> Result<Response> {
    let issue = get_issue(db, id).await?;
    let Some(issue) = issue else {
        return json_error("not_found", "Campaign not found.", 404);
    };
    let org_id = row_str(&issue, "org_id");
    for output in output_ids(&issue)? {
        if let Err(e) = principal.require_output_publish(&output, &org_id) {
            return e.into_response();
        }
    }
    let status = row_str(&issue, "status");
    if matches!(status.as_str(), "sending" | "sent") {
        return json_error(
            "already_published",
            "This campaign is already sending or has been sent.",
            409,
        );
    }

    let est_recipients = count_query(
        db,
        "SELECT COUNT(DISTINCT ep.id) AS cnt
         FROM issue_outputs target
         JOIN output_accounts oa ON oa.output_id = target.output_id
         JOIN accounts a ON a.id = oa.account_id AND a.enabled = 1 AND a.delivery_mode = 'direct'
         JOIN endpoint_subscriptions es ON es.output_id = target.output_id AND es.status = 'confirmed'
         JOIN subscriber_endpoints ep ON ep.id = es.endpoint_id AND ep.channel = a.channel AND ep.status = 'active'
         JOIN subscribers s ON s.id = ep.subscriber_id AND s.status = 'enabled'
         WHERE target.issue_id = ?",
        &[id.into()],
    )
    .await?;
    if let Err((needed, available)) =
        crate::api::billing::check_org_can_publish(env, db, &org_id, est_recipients).await?
    {
        return json_response(
            &serde_json::json!({
                "error": "insufficient_credits",
                "message": format!("Insufficient credits: need {needed}, have {available}."),
                "needed": needed,
                "available": available,
                "orgId": org_id,
            }),
            402,
        );
    }

    let Some(queued) =
        enqueue_issue_deliveries(env, db, id, &row_str(&issue, "updated_at")).await?
    else {
        return json_error(
            "already_published",
            "The campaign changed or was already sent.",
            409,
        );
    };
    let updated = get_issue(db, id)
        .await?
        .ok_or_else(|| Error::from("Issue disappeared"))?;

    json_response(
        &serde_json::json!({
            "ok": true,
            "queued": queued,
            "issue": row_to_json(&updated)?,
        }),
        200,
    )
}

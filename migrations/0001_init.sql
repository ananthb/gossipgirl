-- GossipGirl canonical schema: global users, org-scoped resources, unified grants, and prepaid billing.
-- Single canonical schema (edited in place before production traffic).

-- 1. Orgs (ownership & billing containers)
CREATE TABLE orgs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    currency TEXT NOT NULL DEFAULT 'USD' CHECK (currency IN ('USD', 'INR')),
    credits_balance INTEGER NOT NULL DEFAULT 0,
    billing_exempt INTEGER NOT NULL DEFAULT 0 CHECK (billing_exempt IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- 2. Global authenticated users & sessions
CREATE TABLE users (
    id TEXT PRIMARY KEY,
    oidc_sub TEXT UNIQUE,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    name TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_sessions_user ON sessions(user_id);
CREATE INDEX idx_sessions_expires ON sessions(expires_at);

CREATE TABLE oidc_states (
    state TEXT PRIMARY KEY,
    pkce_verifier TEXT NOT NULL,
    nonce TEXT NOT NULL,
    redirect_to TEXT NOT NULL DEFAULT '/',
    expires_at INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_oidc_states_expires ON oidc_states(expires_at);

-- 3. Unified Org Grants (admin & billing permissions per org)
CREATE TABLE org_permissions (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    can_admin INTEGER NOT NULL DEFAULT 0 CHECK (can_admin IN (0, 1)),
    can_billing INTEGER NOT NULL DEFAULT 0 CHECK (can_billing IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (user_id, org_id)
);
CREATE INDEX idx_org_permissions_org ON org_permissions(org_id);

-- 4. Read-only Content Feeds (`inputs`)
CREATE TABLE inputs (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('hugo_git')),
    config_json TEXT NOT NULL,
    secret_encrypted TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    last_checked_at TEXT,
    last_status TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_inputs_org ON inputs(org_id);

CREATE TABLE input_permissions (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    input_id TEXT NOT NULL REFERENCES inputs(id) ON DELETE CASCADE,
    can_read INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (user_id, input_id)
);

-- 5. Sender Accounts (Email via Cloudflare binding/API, WhatsApp Cloud API, WhatsApp Channels)
CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel')),
    provider TEXT NOT NULL CHECK (provider IN ('cloudflare_email', 'cloudflare_api', 'whatsapp_cloud', 'whatsapp_channel')),
    delivery_mode TEXT NOT NULL DEFAULT 'direct' CHECK (delivery_mode IN ('direct', 'broadcast')),
    external_id TEXT,
    display_address TEXT NOT NULL DEFAULT '',
    config_json TEXT NOT NULL DEFAULT '{}',
    secret_encrypted TEXT,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_accounts_org ON accounts(org_id);
CREATE UNIQUE INDEX idx_accounts_org_channel_external ON accounts(org_id, channel, external_id)
    WHERE external_id IS NOT NULL AND external_id != '';

CREATE TABLE signup_states (
    state TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_signup_states_expires ON signup_states(expires_at);

-- 6. Subscriber Lists (`outputs`)
CREATE TABLE outputs (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    slug TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    from_name TEXT NOT NULL,
    from_email TEXT NOT NULL,
    reply_to TEXT,
    double_optin INTEGER NOT NULL DEFAULT 1,
    public_signup INTEGER NOT NULL DEFAULT 1,
    branding_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (org_id, slug)
);
CREATE INDEX idx_outputs_org ON outputs(org_id);

CREATE TABLE output_accounts (
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel')),
    config_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    PRIMARY KEY (output_id, account_id)
);
CREATE INDEX idx_output_accounts_account ON output_accounts(account_id);

CREATE TABLE output_permissions (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    can_draft INTEGER NOT NULL DEFAULT 0,
    can_publish INTEGER NOT NULL DEFAULT 0,
    can_manage_subscribers INTEGER NOT NULL DEFAULT 0 CHECK (can_manage_subscribers IN (0, 1)),
    PRIMARY KEY (user_id, output_id)
);

-- 7. Subscribers, Contact Endpoints, and Subscriptions (org-scoped)
CREATE TABLE subscribers (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    email TEXT COLLATE NOCASE,
    name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'enabled' CHECK (status IN ('enabled', 'blocklisted')),
    attribs_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_subscribers_org ON subscribers(org_id);
CREATE UNIQUE INDEX idx_subscribers_org_email ON subscribers(org_id, email)
    WHERE email IS NOT NULL AND email != '';

CREATE TABLE subscriber_endpoints (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    subscriber_id TEXT NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp')),
    address TEXT NOT NULL COLLATE NOCASE,
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('unverified', 'active', 'bounced', 'opted_out')),
    verified_at TEXT,
    meta_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (org_id, channel, address)
);
CREATE INDEX idx_subscriber_endpoints_subscriber ON subscriber_endpoints(subscriber_id);

CREATE TABLE subscriptions (
    subscriber_id TEXT NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'unconfirmed'
        CHECK (status IN ('unconfirmed', 'confirmed', 'unsubscribed')),
    confirmed_at TEXT,
    unsubscribed_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (subscriber_id, output_id)
);
CREATE INDEX idx_subscriptions_output_status ON subscriptions(output_id, status);

CREATE TABLE endpoint_subscriptions (
    endpoint_id TEXT NOT NULL REFERENCES subscriber_endpoints(id) ON DELETE CASCADE,
    subscriber_id TEXT NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'unconfirmed'
        CHECK (status IN ('unconfirmed', 'confirmed', 'unsubscribed')),
    confirmed_at TEXT,
    unsubscribed_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (endpoint_id, output_id)
);
CREATE INDEX idx_endpoint_subs_output_status ON endpoint_subscriptions(output_id, status);
CREATE INDEX idx_endpoint_subs_subscriber ON endpoint_subscriptions(subscriber_id);

-- Keep email `subscribers` and `subscriptions` writes synced into multi-channel endpoint tables.
CREATE TRIGGER sync_email_endpoint_insert AFTER INSERT ON subscribers
WHEN NEW.email IS NOT NULL AND trim(NEW.email) != '' BEGIN
    INSERT OR IGNORE INTO subscriber_endpoints (
        id, org_id, subscriber_id, channel, address, status, verified_at, meta_json, created_at, updated_at
    ) VALUES (
        'ep:email:' || NEW.id, NEW.org_id, NEW.id, 'email', NEW.email,
        CASE WHEN NEW.status = 'blocklisted' THEN 'opted_out' ELSE 'active' END,
        NEW.created_at, '{}', NEW.created_at, NEW.updated_at
    );
END;

CREATE TRIGGER sync_email_subscription_insert AFTER INSERT ON subscriptions BEGIN
    INSERT INTO endpoint_subscriptions (
        endpoint_id, subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at
    )
    SELECT ep.id, NEW.subscriber_id, NEW.output_id, NEW.status, NEW.confirmed_at, NEW.unsubscribed_at, NEW.created_at, NEW.updated_at
    FROM subscriber_endpoints ep
    WHERE ep.subscriber_id = NEW.subscriber_id AND ep.channel = 'email'
    ON CONFLICT(endpoint_id, output_id) DO UPDATE SET
        status = excluded.status,
        confirmed_at = excluded.confirmed_at,
        unsubscribed_at = excluded.unsubscribed_at,
        updated_at = excluded.updated_at;
END;

CREATE TRIGGER sync_email_subscription_update AFTER UPDATE ON subscriptions BEGIN
    INSERT INTO endpoint_subscriptions (
        endpoint_id, subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at
    )
    SELECT ep.id, NEW.subscriber_id, NEW.output_id, NEW.status, NEW.confirmed_at, NEW.unsubscribed_at, NEW.created_at, NEW.updated_at
    FROM subscriber_endpoints ep
    WHERE ep.subscriber_id = NEW.subscriber_id AND ep.channel = 'email'
    ON CONFLICT(endpoint_id, output_id) DO UPDATE SET
        status = excluded.status,
        confirmed_at = excluded.confirmed_at,
        unsubscribed_at = excluded.unsubscribed_at,
        updated_at = excluded.updated_at;
END;

-- 8. Scheduled Digests & Campaigns (`issues`)
CREATE TABLE digests (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    input_ids_json TEXT NOT NULL DEFAULT '[]',
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    schedule_cron TEXT NOT NULL DEFAULT '0 9 * * 1',
    window_mode TEXT NOT NULL DEFAULT 'published_since_last_run'
        CHECK (window_mode IN ('published_since_last_run', 'upcoming_days')),
    upcoming_days INTEGER NOT NULL DEFAULT 7,
    use_ai INTEGER NOT NULL DEFAULT 1,
    system_prompt TEXT NOT NULL DEFAULT '',
    approval_mode TEXT NOT NULL DEFAULT 'draft' CHECK (approval_mode IN ('draft', 'auto_send')),
    subject_template TEXT NOT NULL DEFAULT '{{name}} — {{date}}',
    enabled INTEGER NOT NULL DEFAULT 1,
    last_run_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_digests_org ON digests(org_id);
CREATE INDEX idx_digests_output ON digests(output_id);

CREATE TABLE digest_outputs (
    digest_id TEXT NOT NULL REFERENCES digests(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    PRIMARY KEY (digest_id, output_id)
);

CREATE TABLE issues (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    digest_id TEXT REFERENCES digests(id) ON DELETE SET NULL,
    subject TEXT NOT NULL,
    body_markdown TEXT NOT NULL DEFAULT '',
    body_html TEXT,
    status TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'scheduled', 'sending', 'sent', 'failed')),
    created_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    total_count INTEGER NOT NULL DEFAULT 0,
    sent_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    sent_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_issues_org ON issues(org_id);
CREATE INDEX idx_issues_output_status ON issues(output_id, status);

CREATE TABLE issue_outputs (
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    PRIMARY KEY (issue_id, output_id)
);

CREATE TABLE issue_variants (
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel')),
    subject TEXT NOT NULL DEFAULT '',
    body_markdown TEXT NOT NULL DEFAULT '',
    body_html TEXT,
    body_text TEXT NOT NULL DEFAULT '',
    template_name TEXT,
    template_lang TEXT,
    template_params_json TEXT NOT NULL DEFAULT '[]',
    button_url_param TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (issue_id, channel)
);

CREATE TABLE digest_runs (
    id TEXT PRIMARY KEY,
    digest_id TEXT NOT NULL REFERENCES digests(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('completed', 'skipped_empty', 'failed')),
    items_found INTEGER NOT NULL DEFAULT 0,
    issue_id TEXT REFERENCES issues(id) ON DELETE SET NULL,
    error TEXT,
    started_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX idx_digest_runs_digest_started ON digest_runs(digest_id, started_at);

CREATE TABLE digest_sent_items (
    digest_id TEXT NOT NULL REFERENCES digests(id) ON DELETE CASCADE,
    input_id TEXT NOT NULL REFERENCES inputs(id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    sent_at TEXT NOT NULL,
    PRIMARY KEY (digest_id, input_id, item_key)
);

-- 9. Multi-channel Deliveries, Billing & Rate Limits
CREATE TABLE deliveries (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    output_id TEXT REFERENCES outputs(id) ON DELETE SET NULL,
    account_id TEXT REFERENCES accounts(id) ON DELETE SET NULL,
    channel TEXT NOT NULL DEFAULT 'email'
        CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel')),
    subscriber_id TEXT REFERENCES subscribers(id) ON DELETE CASCADE,
    endpoint_id TEXT REFERENCES subscriber_endpoints(id) ON DELETE SET NULL,
    email TEXT NOT NULL DEFAULT '',
    address TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'sent', 'delivered', 'read', 'failed')),
    provider_message_id TEXT,
    charged INTEGER NOT NULL DEFAULT 0 CHECK (charged IN (0, 1)),
    attempts INTEGER NOT NULL DEFAULT 0,
    lease_until INTEGER,
    last_error TEXT,
    sent_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_deliveries_issue_status ON deliveries(issue_id, status);
CREATE UNIQUE INDEX idx_deliveries_issue_endpoint
    ON deliveries(issue_id, endpoint_id) WHERE endpoint_id IS NOT NULL;
CREATE UNIQUE INDEX idx_deliveries_issue_broadcast
    ON deliveries(issue_id, account_id) WHERE endpoint_id IS NULL AND account_id IS NOT NULL;
CREATE INDEX idx_deliveries_provider_msg
    ON deliveries(provider_message_id) WHERE provider_message_id IS NOT NULL;

CREATE TABLE payments (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    razorpay_payment_id TEXT UNIQUE,
    razorpay_order_id TEXT NOT NULL,
    amount INTEGER NOT NULL,
    credits INTEGER NOT NULL DEFAULT 0,
    currency TEXT NOT NULL CHECK (currency IN ('USD', 'INR')),
    status TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_payments_org ON payments(org_id, created_at);

CREATE TABLE credit_ledger (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    delta INTEGER NOT NULL,
    reason TEXT NOT NULL,
    ref_id TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_credit_ledger_org ON credit_ledger(org_id, created_at);

CREATE TABLE rate_limits (
    bucket TEXT PRIMARY KEY,
    count INTEGER NOT NULL DEFAULT 0,
    window_start INTEGER NOT NULL
);

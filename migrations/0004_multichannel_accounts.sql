-- Multi-channel Subscriber Lists, Sender Accounts (Email, WhatsApp Cloud API,
-- WhatsApp Channels), Contact Endpoints, Channel Variants, and Multi-Channel Deliveries.

PRAGMA foreign_keys = OFF;

-- 1. Sender Accounts (Email, WhatsApp Cloud API, WhatsApp Channels).
CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel')),
    provider TEXT NOT NULL CHECK (provider IN ('cloudflare_email', 'whatsapp_cloud', 'whatsapp_channel')),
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
CREATE UNIQUE INDEX idx_accounts_channel_external ON accounts(channel, external_id)
    WHERE external_id IS NOT NULL AND external_id != '';

-- 2. WhatsApp Embedded Signup one-shot OAuth state nonces.
CREATE TABLE signup_states (
    state TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_signup_states_expires ON signup_states(expires_at);

-- 3. Attach Sender Accounts to Subscriber Lists (`outputs`).
CREATE TABLE output_accounts (
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel')),
    config_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    PRIMARY KEY (output_id, account_id)
);
CREATE INDEX idx_output_accounts_account ON output_accounts(account_id);

-- Backfill one email account per existing output with a from_email.
INSERT INTO accounts (
    id, name, channel, provider, delivery_mode, external_id, display_address,
    config_json, secret_encrypted, enabled, status, created_at, updated_at
)
SELECT
    'acct:email:' || id,
    name || ' (Email)',
    'email',
    'cloudflare_email',
    'direct',
    NULL,
    from_email,
    json_object('fromName', from_name, 'fromEmail', from_email, 'replyTo', COALESCE(reply_to, '')),
    NULL,
    1,
    'active',
    created_at,
    updated_at
FROM outputs
WHERE trim(from_email) != '';

INSERT INTO output_accounts (output_id, account_id, channel, config_json, created_at)
SELECT
    id,
    'acct:email:' || id,
    'email',
    json_object('fromName', from_name, 'fromEmail', from_email, 'replyTo', COALESCE(reply_to, '')),
    created_at
FROM outputs
WHERE trim(from_email) != '';

-- 4. Make `subscribers.email` nullable so WhatsApp-only subscribers can exist.
CREATE TABLE subscribers_new (
    id TEXT PRIMARY KEY,
    email TEXT UNIQUE COLLATE NOCASE,
    name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'enabled' CHECK (status IN ('enabled', 'blocklisted')),
    attribs_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
INSERT INTO subscribers_new (id, email, name, status, attribs_json, created_at, updated_at)
SELECT id, email, name, status, attribs_json, created_at, updated_at FROM subscribers;
DROP TABLE subscribers;
ALTER TABLE subscribers_new RENAME TO subscribers;

-- 5. Multi-channel Contact Endpoints per Subscriber (email, whatsapp).
CREATE TABLE subscriber_endpoints (
    id TEXT PRIMARY KEY,
    subscriber_id TEXT NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp')),
    address TEXT NOT NULL COLLATE NOCASE,
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('unverified', 'active', 'bounced', 'opted_out')),
    verified_at TEXT,
    meta_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (channel, address)
);
CREATE INDEX idx_subscriber_endpoints_subscriber ON subscriber_endpoints(subscriber_id);

-- Backfill existing email subscribers into `subscriber_endpoints`.
INSERT INTO subscriber_endpoints (
    id, subscriber_id, channel, address, status, verified_at, meta_json, created_at, updated_at
)
SELECT
    'ep:email:' || id,
    id,
    'email',
    email,
    CASE WHEN status = 'blocklisted' THEN 'opted_out' ELSE 'active' END,
    created_at,
    '{}',
    created_at,
    updated_at
FROM subscribers
WHERE email IS NOT NULL AND trim(email) != '';

-- 6. Per-endpoint list subscriptions (independent Email vs WhatsApp opt-in/out).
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

INSERT INTO endpoint_subscriptions (
    endpoint_id, subscriber_id, output_id, status, confirmed_at, unsubscribed_at, created_at, updated_at
)
SELECT
    ep.id,
    sub.subscriber_id,
    sub.output_id,
    sub.status,
    sub.confirmed_at,
    sub.unsubscribed_at,
    sub.created_at,
    sub.updated_at
FROM subscriptions sub
JOIN subscriber_endpoints ep ON ep.subscriber_id = sub.subscriber_id AND ep.channel = 'email';

-- 7. Per-channel Campaign Variants (email / whatsapp / whatsapp_channel).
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

-- Backfill existing issues as email variants.
INSERT INTO issue_variants (
    issue_id, channel, subject, body_markdown, body_html, body_text, created_at, updated_at
)
SELECT
    id, 'email', subject, body_markdown, body_html, body_markdown, created_at, updated_at
FROM issues;

-- 8. Rebuild `deliveries` for multi-channel endpoints, broadcasts, and webhook statuses.
CREATE TABLE deliveries_new (
    id TEXT PRIMARY KEY,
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
    attempts INTEGER NOT NULL DEFAULT 0,
    lease_until INTEGER,
    last_error TEXT,
    sent_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO deliveries_new (
    id, issue_id, output_id, account_id, channel, subscriber_id, endpoint_id,
    email, address, status, provider_message_id, attempts, lease_until,
    last_error, sent_at, created_at, updated_at
)
SELECT
    d.id,
    d.issue_id,
    COALESCE(d.output_id, i.output_id),
    CASE WHEN oa.account_id IS NOT NULL THEN oa.account_id ELSE NULL END,
    'email',
    d.subscriber_id,
    ep.id,
    d.email,
    d.email,
    d.status,
    NULL,
    d.attempts,
    d.lease_until,
    d.last_error,
    d.sent_at,
    d.created_at,
    d.updated_at
FROM deliveries d
JOIN issues i ON i.id = d.issue_id
LEFT JOIN subscriber_endpoints ep
    ON ep.subscriber_id = d.subscriber_id AND ep.channel = 'email'
LEFT JOIN output_accounts oa
    ON oa.output_id = COALESCE(d.output_id, i.output_id) AND oa.channel = 'email';

DROP TABLE deliveries;
ALTER TABLE deliveries_new RENAME TO deliveries;

CREATE INDEX idx_deliveries_issue_status ON deliveries(issue_id, status);
CREATE UNIQUE INDEX idx_deliveries_issue_endpoint
    ON deliveries(issue_id, endpoint_id) WHERE endpoint_id IS NOT NULL;
CREATE UNIQUE INDEX idx_deliveries_issue_broadcast
    ON deliveries(issue_id, account_id) WHERE endpoint_id IS NULL AND account_id IS NOT NULL;
CREATE INDEX idx_deliveries_provider_msg
    ON deliveries(provider_message_id) WHERE provider_message_id IS NOT NULL;

-- Keep legacy email signup/preference writes synced into multi-channel endpoint tables.
CREATE TRIGGER sync_email_endpoint_insert AFTER INSERT ON subscribers
WHEN NEW.email IS NOT NULL AND trim(NEW.email) != '' BEGIN
    INSERT OR IGNORE INTO subscriber_endpoints (
        id, subscriber_id, channel, address, status, verified_at, meta_json, created_at, updated_at
    ) VALUES (
        'ep:email:' || NEW.id, NEW.id, 'email', NEW.email,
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

PRAGMA foreign_keys = ON;

-- Add Instagram channel support, generalized input kinds
-- (hugo_git, instagram_graph, whatsapp_inbound, whatsapp_channel),
-- token expiry tracking, issue variant media URLs, and captured inbound items.

PRAGMA foreign_keys = OFF;

-- 1. inputs: widen kind CHECK and add optional account_id
CREATE TABLE inputs_new (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('hugo_git', 'instagram_graph', 'whatsapp_inbound', 'whatsapp_channel')),
    account_id TEXT REFERENCES accounts(id) ON DELETE SET NULL,
    config_json TEXT NOT NULL,
    secret_encrypted TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    last_checked_at TEXT,
    last_status TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
INSERT INTO inputs_new (id, org_id, name, kind, account_id, config_json, secret_encrypted, enabled, last_checked_at, last_status, created_at, updated_at)
SELECT id, org_id, name, kind, NULL, config_json, secret_encrypted, enabled, last_checked_at, last_status, created_at, updated_at FROM inputs;
DROP TABLE inputs;
ALTER TABLE inputs_new RENAME TO inputs;
CREATE INDEX idx_inputs_org ON inputs(org_id);
CREATE INDEX idx_inputs_account ON inputs(account_id) WHERE account_id IS NOT NULL;

-- 2. accounts: add instagram channel/provider and token_expires_at
CREATE TABLE accounts_new (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel', 'instagram')),
    provider TEXT NOT NULL CHECK (provider IN ('cloudflare_email', 'cloudflare_api', 'whatsapp_cloud', 'whatsapp_channel', 'instagram_graph')),
    delivery_mode TEXT NOT NULL DEFAULT 'direct' CHECK (delivery_mode IN ('direct', 'broadcast')),
    external_id TEXT,
    display_address TEXT NOT NULL DEFAULT '',
    config_json TEXT NOT NULL DEFAULT '{}',
    secret_encrypted TEXT,
    token_expires_at TEXT,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
INSERT INTO accounts_new (id, org_id, name, channel, provider, delivery_mode, external_id, display_address, config_json, secret_encrypted, token_expires_at, enabled, status, created_at, updated_at)
SELECT id, org_id, name, channel, provider, delivery_mode, external_id, display_address, config_json, secret_encrypted, NULL, enabled, status, created_at, updated_at FROM accounts;
DROP TABLE accounts;
ALTER TABLE accounts_new RENAME TO accounts;
CREATE INDEX idx_accounts_org ON accounts(org_id);
CREATE UNIQUE INDEX idx_accounts_org_channel_external ON accounts(org_id, channel, external_id)
    WHERE external_id IS NOT NULL AND external_id != '';

-- 3. output_accounts: allow instagram channel
CREATE TABLE output_accounts_new (
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel', 'instagram')),
    config_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    PRIMARY KEY (output_id, account_id)
);
INSERT INTO output_accounts_new (output_id, account_id, channel, config_json, created_at)
SELECT output_id, account_id, channel, config_json, created_at FROM output_accounts;
DROP TABLE output_accounts;
ALTER TABLE output_accounts_new RENAME TO output_accounts;
CREATE INDEX idx_output_accounts_account ON output_accounts(account_id);

-- 4. issue_variants: allow instagram channel and add media_urls_json
CREATE TABLE issue_variants_new (
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel', 'instagram')),
    subject TEXT NOT NULL DEFAULT '',
    body_markdown TEXT NOT NULL DEFAULT '',
    body_html TEXT,
    body_text TEXT NOT NULL DEFAULT '',
    template_name TEXT,
    template_lang TEXT,
    template_params_json TEXT NOT NULL DEFAULT '[]',
    button_url_param TEXT,
    media_urls_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (issue_id, channel)
);
INSERT INTO issue_variants_new (issue_id, channel, subject, body_markdown, body_html, body_text, template_name, template_lang, template_params_json, button_url_param, media_urls_json, created_at, updated_at)
SELECT issue_id, channel, subject, body_markdown, body_html, body_text, template_name, template_lang, template_params_json, button_url_param, '[]', created_at, updated_at FROM issue_variants;
DROP TABLE issue_variants;
ALTER TABLE issue_variants_new RENAME TO issue_variants;

-- 5. deliveries: allow instagram channel
CREATE TABLE deliveries_new (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    output_id TEXT REFERENCES outputs(id) ON DELETE SET NULL,
    account_id TEXT REFERENCES accounts(id) ON DELETE SET NULL,
    channel TEXT NOT NULL DEFAULT 'email'
        CHECK (channel IN ('email', 'whatsapp', 'whatsapp_channel', 'instagram')),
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
INSERT INTO deliveries_new (id, org_id, issue_id, output_id, account_id, channel, subscriber_id, endpoint_id, email, address, status, provider_message_id, charged, attempts, lease_until, last_error, sent_at, created_at, updated_at)
SELECT id, org_id, issue_id, output_id, account_id, channel, subscriber_id, endpoint_id, email, address, status, provider_message_id, charged, attempts, lease_until, last_error, sent_at, created_at, updated_at FROM deliveries;
DROP TABLE deliveries;
ALTER TABLE deliveries_new RENAME TO deliveries;
CREATE INDEX idx_deliveries_issue_status ON deliveries(issue_id, status);
CREATE UNIQUE INDEX idx_deliveries_issue_endpoint
    ON deliveries(issue_id, endpoint_id) WHERE endpoint_id IS NOT NULL;
CREATE UNIQUE INDEX idx_deliveries_issue_broadcast
    ON deliveries(issue_id, account_id) WHERE endpoint_id IS NULL AND account_id IS NOT NULL;
CREATE INDEX idx_deliveries_provider_msg
    ON deliveries(provider_message_id) WHERE provider_message_id IS NOT NULL;

-- 6. Webhook-captured inbound content items (e.g. WhatsApp Cloud API inbound messages)
CREATE TABLE IF NOT EXISTS captured_input_items (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    input_id TEXT NOT NULL REFERENCES inputs(id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    url TEXT NOT NULL DEFAULT '',
    media_urls_json TEXT NOT NULL DEFAULT '[]',
    sender_address TEXT NOT NULL DEFAULT '',
    published_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE (input_id, item_key)
);
CREATE INDEX IF NOT EXISTS idx_captured_input_items_input_pub
    ON captured_input_items(input_id, published_at DESC, created_at DESC);

PRAGMA foreign_keys = ON;

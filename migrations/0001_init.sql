-- GossipGirl initial schema (single-instance per deployment; no tenant_id).

CREATE TABLE users (
    id TEXT PRIMARY KEY,
    oidc_sub TEXT UNIQUE,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    name TEXT,
    role TEXT NOT NULL DEFAULT 'editor' CHECK (role IN ('admin', 'editor', 'viewer')),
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

CREATE TABLE inputs (
    id TEXT PRIMARY KEY,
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

CREATE TABLE input_permissions (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    input_id TEXT NOT NULL REFERENCES inputs(id) ON DELETE CASCADE,
    can_read INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (user_id, input_id)
);

CREATE TABLE outputs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    from_name TEXT NOT NULL,
    from_email TEXT NOT NULL,
    reply_to TEXT,
    double_optin INTEGER NOT NULL DEFAULT 1,
    public_signup INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE output_permissions (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    can_draft INTEGER NOT NULL DEFAULT 0,
    can_publish INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, output_id)
);

CREATE TABLE subscribers (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'enabled' CHECK (status IN ('enabled', 'blocklisted')),
    attribs_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE subscriptions (
    subscriber_id TEXT NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    output_id TEXT NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'unconfirmed' CHECK (status IN ('unconfirmed', 'confirmed', 'unsubscribed')),
    confirmed_at TEXT,
    unsubscribed_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (subscriber_id, output_id)
);
CREATE INDEX idx_subscriptions_output_status ON subscriptions(output_id, status);

CREATE TABLE digests (
    id TEXT PRIMARY KEY,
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
CREATE INDEX idx_digests_output ON digests(output_id);

CREATE TABLE issues (
    id TEXT PRIMARY KEY,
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
CREATE INDEX idx_issues_output_status ON issues(output_id, status);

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

CREATE TABLE deliveries (
    id TEXT PRIMARY KEY,
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    subscriber_id TEXT NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'sent', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    sent_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (issue_id, subscriber_id)
);
CREATE INDEX idx_deliveries_issue_status ON deliveries(issue_id, status);

CREATE TABLE rate_limits (
    bucket TEXT PRIMARY KEY,
    count INTEGER NOT NULL DEFAULT 0,
    window_start INTEGER NOT NULL
);

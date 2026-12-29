-- Persist Razorpay orders server-side so payment verification uses
-- authoritative order terms rather than client-supplied credits/currency.

CREATE TABLE IF NOT EXISTS billing_orders (
    order_id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    credits INTEGER NOT NULL,
    currency TEXT NOT NULL,
    amount INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'created' CHECK (status IN ('created', 'captured')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_billing_orders_org
    ON billing_orders(org_id, created_at DESC);

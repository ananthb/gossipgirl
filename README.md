# GossipGirl

Self-hostable newsletter, double opt-in subscription, and AI-assisted digest studio running as a single Rust Cloudflare Worker with an Elm SPA frontend.

GossipGirl follows a **single-instance-per-deployment** model designed around three concepts:

- **Inputs** (read-only): content sources such as Hugo sites in GitHub or Forgejo repositories.
- **Outputs** (write-only): newsletter lists with per-user `can_draft` and `can_publish` permissions.
- **People**: team users authenticated via any standard OIDC provider, and newsletter subscribers with double opt-in and self-service preference management.

## Features

- **Cloudflare-native stack**: D1, Queues (with DLQ), R2 media storage, Email Service (`[[send_email]]`), Workers AI, and hourly cron triggers.
- **Public signup drop-in**: `GET`/`POST`/`OPTIONS /api/site-subscription` with Origin CORS allowlisting, Turnstile verification, single (`list`) or multi-list (`lists` / `l`) signup, D1 rate limiting, and double opt-in emails showing real output names.
- **RFC 8058 unsubscribe & preference center**: HMAC-SHA256 signed `/subscription/optin/:token`, `/subscription/unsub/:token`, and `/subscription/manage/:token` routes.
- **Hugo Git inputs**: Reads YAML (`---`) and TOML (`+++`) frontmatter from GitHub or Forgejo repos, skips drafts, and filters by `published_since_last_run` or `upcoming_days`.
- **Scheduled digests**: Hourly cron evaluates each digest's 5-field UTC schedule, skips empty runs, deduplicates via `digest_sent_items`, drafts via Workers AI (`@cf/meta/llama-4-scout-17b-16e-instruct`) or deterministic Markdown, and supports `draft` or `auto_send` approval modes.
- **Strict security posture**: PKCE OIDC + RS256 JWKS verification via WebCrypto, hashed D1 sessions, `X-GossipGirl-Request: 1` CSRF guard, AES-256-GCM encrypted input tokens, SHA-384 Subresource Integrity, and `script-src 'self'` CSP.

## Quick start

1. Create Cloudflare resources and update `wrangler.toml`:
   ```sh
   wrangler d1 create gossipgirl
   wrangler queues create gossipgirl-send
   wrangler queues create gossipgirl-send-dlq
   wrangler r2 bucket create gossipgirl-media
   ```
2. Apply migrations:
   ```sh
   wrangler d1 migrations apply gossipgirl --remote
   ```
3. Configure secrets:
   ```sh
   wrangler secret put TOKEN_SIGNING_SECRET
   wrangler secret put ENCRYPTION_KEY
   wrangler secret put OIDC_CLIENT_SECRET
   wrangler secret put TURNSTILE_SECRET_KEY # optional
   ```
4. Set environment variables in `wrangler.toml` or the Cloudflare Dashboard (`PUBLIC_BASE_URL`, `DEFAULT_FROM_EMAIL`, `SIGNUP_DOMAINS`, `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_ADMIN_EMAILS`).
5. Build and deploy:
   ```sh
   npm ci
   npm run deploy
   ```

## Local development

Set `DEV_MODE = "1"` in `.dev.vars` (never in production) to enable `POST /auth/dev-login` and stub Workers AI digest drafting.

```sh
./scripts/build-frontend.sh dev
wrangler d1 migrations apply gossipgirl --local
wrangler dev
```

## Public signup integration

Point any HTML form or fetch client at `https://lists.example.com/api/site-subscription`:

```html
<form action="https://lists.example.com/api/site-subscription" method="post">
  <input type="email" name="email" required placeholder="you@example.com">
  <input type="hidden" name="l" value="OUTPUT_UUID">
  <button type="submit">Subscribe</button>
</form>
```

## License

AGPL-3.0-only. See [LICENSE](LICENSE).

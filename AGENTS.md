# AGENTS.md

GossipGirl is a self-hostable newsletter, double opt-in subscription, and
AI-assisted digest studio built as a Rust Cloudflare Worker with an Elm 0.19.2
SPA, D1 database, Queues, R2 media storage, and Cloudflare Email Service.

## Architecture

- **Backend (`src/`)**: Rust compiled to `wasm32-unknown-unknown` via
  `worker-build`.
  - Global `users` and `sessions` with unified grants across `org_permissions`
    (`can_admin`, `can_billing`), `input_permissions`, and `output_permissions`.
  - `orgs` is the ownership and prepaid billing unit (`1,000 credits = $1 USD / 100 INR`,
    Razorpay Orders + `/webhook/razorpay`).
  - Email delivery supports both built-in `[[send_email]]` (`cloudflare_email`)
    and BYO Cloudflare account REST API (`cloudflare_api`).
  - WhatsApp Cloud API / Channels support is behind the optional Cargo feature
    `whatsapp` (off by default).
- **Frontend (`frontend/src/`)**: Elm 0.19.2 SPA compiled to `public/app.js`
  via `./scripts/build-frontend.sh`.
- **Database (`migrations/0001_init.sql`)**: Single canonical SQLite/D1 schema.

## Build & Verification

Run all checks before opening a PR:

```sh
./scripts/build-frontend.sh
cargo fmt --check
cargo test --lib
cargo test --lib --features whatsapp
cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings
```

## Deployment (Tag-Driven)

Merges to `main` run CI only (`.github/workflows/ci.yml`). **Production deploys
are triggered by pushing a `v*` git tag** (`.github/workflows/deploy.yml`),
which applies D1 migrations and runs `wrangler deploy --keep-vars`:

```sh
git tag v0.x.y main
git push origin v0.x.y
```

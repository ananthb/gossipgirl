#!/usr/bin/env bash
# Build the Elm frontend and Rust Cloudflare Worker wasm bundle.
set -euo pipefail

cd "$(dirname "$0")/.."

./scripts/build-frontend.sh

if [ ! -s public/app.js ]; then
    echo "build-worker.sh: public/app.js was not produced" >&2
    exit 1
fi

if ! command -v worker-build >/dev/null 2>&1; then
    if ! command -v cargo >/dev/null 2>&1; then
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
            | sh -s -- -y --profile minimal --default-toolchain none
    fi
    # shellcheck disable=SC1091
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
    cargo install -q worker-build --version ^0.9
fi

exec worker-build --release

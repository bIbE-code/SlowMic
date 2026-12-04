#!/usr/bin/env bash
set -euo pipefail

# Resolve repository root so the script works from any working directory.
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

echo "[verify] cargo fmt --all -- --check"
cargo fmt --all -- --check

echo "[verify] cargo test"
cargo test

echo "[verify] cargo check"
cargo check

echo "[verify] cargo clippy --all-targets --all-features -- -D warnings"
cargo clippy --all-targets --all-features -- -D warnings

echo "[verify] cargo check -p slowmic-desktop"
cargo check -p slowmic-desktop

echo "[verify] cargo clippy -p slowmic-desktop --all-targets --all-features -- -D warnings"
cargo clippy -p slowmic-desktop --all-targets --all-features -- -D warnings

echo "[verify] cargo test -p slowmic-desktop"
cargo test -p slowmic-desktop

echo "[verify] verify ring-only desktop dependencies"
if cargo tree -p slowmic-desktop --edges normal | grep -E "aws-lc|alsa|clap|qr2term"; then
    echo "Forbidden dependency detected in slowmic-desktop dependency tree" >&2
    exit 1
fi

if command -v node >/dev/null 2>&1; then
    echo "[verify] node --check web/app.js web/worklet.js desktop-ui/app.js"
    node --check web/app.js
    node --check web/worklet.js
    if [ -f desktop-ui/app.js ]; then
        node --check desktop-ui/app.js
    fi

    if [ -f scripts/test-web.mjs ]; then
        echo "[verify] node --test scripts/test-web.mjs"
        node --test scripts/test-web.mjs
    fi
else
    echo "[verify] node not found; skipping JavaScript syntax and unit checks" >&2
fi

echo "[verify] All checks passed."

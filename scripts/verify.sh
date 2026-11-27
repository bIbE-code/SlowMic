#!/usr/bin/env bash
set -euo pipefail

# Resolve repository root so the script works from any working directory.
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

echo "[verify] cargo fmt --check"
cargo fmt --check

echo "[verify] cargo test"
cargo test

echo "[verify] cargo check"
cargo check

echo "[verify] cargo clippy --all-targets --all-features -- -D warnings"
cargo clippy --all-targets --all-features -- -D warnings

if command -v node >/dev/null 2>&1; then
    echo "[verify] node --check web/app.js web/worklet.js"
    node --check web/app.js
    node --check web/worklet.js

    if [ -f scripts/test-web.mjs ]; then
        echo "[verify] node --test scripts/test-web.mjs"
        node --test scripts/test-web.mjs
    fi
else
    echo "[verify] node not found; skipping JavaScript syntax and unit checks" >&2
fi

echo "[verify] All checks passed."

#!/usr/bin/env bash
set -euo pipefail

cleanup() {
    trap - EXIT TERM INT
    kill 0 2>/dev/null || true
}
trap cleanup EXIT TERM INT

cd /app/frontend
lock_hash="$(sha256sum package.json package-lock.json 2>/dev/null | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.lock-hash || "$(cat node_modules/.lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    npm install
    echo "${lock_hash}" > node_modules/.lock-hash
fi

(cd /app/frontend && exec npm run dev) &
(cd /app/backend && exec watchexec --restart --watch src --watch migrations --watch build.rs --watch Cargo.toml --watch Cargo.lock -- cargo run) &

wait -n

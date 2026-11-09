#!/usr/bin/env bash
set -euo pipefail

cleanup() {
    trap - EXIT TERM INT
    kill 0 2>/dev/null || true
}
trap cleanup EXIT TERM INT

# /app is the repo root (a pnpm workspace); install only the frontend and what it uses (ui-kit).
cd /app
lock_hash="$(cat pnpm-lock.yaml package.json ui-kit/package.json system/frontend/package.json | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.system-lock-hash || "$(cat node_modules/.system-lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    # No TTY to confirm on, so let pnpm rebuild node_modules when its layout changes.
    pnpm install --filter 'brxsys-system-frontend...' --config.confirmModulesPurge=false
    echo "${lock_hash}" > node_modules/.system-lock-hash
fi

(cd /app/system/frontend && exec pnpm dev) &
(cd /app/system/backend && exec watchexec --restart --watch src --watch migrations --watch build.rs --watch Cargo.toml --watch Cargo.lock -- cargo run) &

wait -n

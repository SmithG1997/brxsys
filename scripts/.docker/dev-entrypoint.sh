#!/usr/bin/env bash
set -euo pipefail

# The Docker socket's gid differs per host, so join its group here and drop root, instead of a fixed group_add.
if [[ "$(id -u)" == 0 ]]; then
    groups=dev
    [[ -S /var/run/docker.sock ]] && groups+=",$(stat -c %g /var/run/docker.sock)"
    exec setpriv --reuid=dev --regid=dev --groups="${groups}" env HOME=/home/dev USER=dev "$0" "$@"
fi

cleanup() {
    trap - EXIT TERM INT
    kill 0 2>/dev/null || true
}
trap cleanup EXIT TERM INT

# /app is the repo root (a pnpm workspace); install only the frontend and what it uses (ui-kit).
cd /app
lock_hash="$(cat pnpm-lock.yaml package.json ui-kit/package.json client/package.json scripts/frontend/package.json | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.scripts-lock-hash || "$(cat node_modules/.scripts-lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    # No TTY to confirm on, so let pnpm rebuild node_modules when its layout changes.
    pnpm install --filter 'brxsys-scripts-frontend...' --config.confirmModulesPurge=false
    echo "${lock_hash}" > node_modules/.scripts-lock-hash
fi

(cd /app/scripts/frontend && exec pnpm dev) &
(cd /app/scripts/backend && exec watchexec --restart --watch src --watch migrations --watch Cargo.toml --watch Cargo.lock --watch ../../agent/tool-api/src -- cargo run) &

wait -n

#!/usr/bin/env bash
set -euo pipefail

# The Docker socket's gid differs per host, so join its group here and drop root, instead of a fixed group_add.
if [[ "$(id -u)" == 0 ]]; then
    groups=dev
    [[ -S /var/run/docker.sock ]] && groups+=",$(stat -c %g /var/run/docker.sock)"
    exec setpriv --reuid=dev --regid=dev --groups="${groups}" env HOME=/home/dev USER=dev "$0" "$@"
fi

pids=()
# Waits for the children, so the container lives until the system has stopped its packages.
cleanup() {
    trap - EXIT TERM INT
    kill "${pids[@]}" 2>/dev/null || true
    wait
}
trap cleanup EXIT TERM INT

# /app is the repo root (a pnpm workspace); install only the frontend and what it uses (ui-kit).
cd /app
lock_hash="$(cat pnpm-lock.yaml package.json ui-kit/package.json client/package.json system/frontend/package.json | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.system-lock-hash || "$(cat node_modules/.system-lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    # No TTY to confirm on, so let pnpm rebuild node_modules when its layout changes.
    pnpm install --filter 'brxsys-system-frontend...' --config.confirmModulesPurge=false
    echo "${lock_hash}" > node_modules/.system-lock-hash
fi

(cd /app/system/frontend && exec pnpm dev) &
pids+=($!)
# The stop timeout covers the system stopping its packages (10 s each, at once).
(cd /app/system/backend && exec watchexec --restart --stop-timeout 20s --watch src --watch migrations --watch build.rs --watch Cargo.toml --watch Cargo.lock -- cargo run) &
pids+=($!)

wait -n

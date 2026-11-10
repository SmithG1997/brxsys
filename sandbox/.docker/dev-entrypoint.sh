#!/usr/bin/env bash
set -euo pipefail

# Starts as root for incusd; the dev tools run as dev, so files written to bind mounts keep host
# ownership. dev is in incus-admin, so the backend can use the socket.
source /usr/local/lib/sandbox/incus-start.sh
as_dev() {
    setpriv --reuid=dev --regid=dev --init-groups env HOME=/home/dev "$@"
}
# The backend also reaches the VMs' screens, which only root can (see incus-start.sh), as the
# release image's backend runs as root: it may bypass file permissions, still as dev.
as_dev_backend() {
    setpriv --reuid=dev --regid=dev --init-groups --inh-caps=+dac_override \
        --ambient-caps=+dac_override env HOME=/home/dev "$@"
}

cleanup() {
    trap - EXIT TERM INT
    stop_incus
    kill 0 2>/dev/null || true
}
trap cleanup EXIT TERM INT

# /app is the repo root (a pnpm workspace); install only the frontend and what it uses (ui-kit).
cd /app
lock_hash="$(cat pnpm-lock.yaml package.json ui-kit/package.json client/package.json sandbox/frontend/package.json | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.sandbox-lock-hash || "$(cat node_modules/.sandbox-lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    # No TTY to confirm on, so let pnpm rebuild node_modules when its layout changes.
    as_dev pnpm install --filter 'brxsys-sandbox-frontend...' --config.confirmModulesPurge=false
    as_dev sh -c "echo ${lock_hash} > node_modules/.sandbox-lock-hash"
fi

(cd /app/sandbox/frontend && as_dev pnpm dev) &
frontend=$!
(cd /app/sandbox/backend && as_dev_backend watchexec --restart --watch src --watch Cargo.toml --watch Cargo.lock --watch ../../agent/tool-api/src -- cargo run) &
backend=$!

# Ends with the dev tools; incusd going down only shows in the app.
wait -n "${frontend}" "${backend}"

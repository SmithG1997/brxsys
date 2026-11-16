#!/usr/bin/env bash
set -euo pipefail

# Starts as root for incusd; the dev tools run as dev, so files written to bind mounts keep host
# ownership. dev is in incus-admin, so the backend can use the socket.
source /usr/local/lib/environment-incus/incus-start.sh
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
lock_hash="$(cat pnpm-lock.yaml package.json ui-kit/package.json client/package.json environment-incus/frontend/package.json | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.environment-incus-lock-hash || "$(cat node_modules/.environment-incus-lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    # No TTY to confirm on, so let pnpm rebuild node_modules when its layout changes.
    as_dev pnpm install --filter 'brxsys-environment-incus-frontend...' --config.confirmModulesPurge=false
    as_dev sh -c "echo ${lock_hash} > node_modules/.environment-incus-lock-hash"
fi

(cd /app/environment-incus/frontend && as_dev pnpm dev) &
frontend=$!
(cd /app/environment-incus/backend && as_dev_backend watchexec --restart --watch src --watch Cargo.toml --watch Cargo.lock --watch ../../environment/provider-api/src -- cargo run) &
backend=$!

# Ends with the dev tools; incusd going down only shows in the app.
wait -n "${frontend}" "${backend}"

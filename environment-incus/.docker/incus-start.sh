# Starts incusd in the background, keeping its state in $INCUS_DIR, and sets it up on its first
# start (incus-preseed.yaml). Sourced by the entrypoints; sets $incusd to the daemon's pid.
#
# incusd needs a privileged container: the manifest requests the privileged permission, and the
# composes run it privileged. Without that it may not start or run environments; the app still
# runs and says so.

export INCUS_DIR="${INCUS_DIR:-/data/incus}"
mkdir -p "${INCUS_DIR}"

# Where QEMU serves the VMs' screens as VNC (the VMs are made with it, see the backend's vms.rs).
# Incus runs QEMU with umask 027, so the sockets are root's and only readable by the group: the app
# reaches them as root (in dev, with CAP_DAC_OVERRIDE).
export VNC_DIR="${VNC_DIR:-/run/environment-incus/vnc}"
mkdir -p "${VNC_DIR}"
chgrp incus-admin "${VNC_DIR}"
chmod 2770 "${VNC_DIR}"

# The socket's group, so the app can use it without being root. Debian keeps the daemon and the agent
# it puts into VMs off PATH, and Incus looks for the agent on PATH, as Debian's service sets it.
PATH="/usr/libexec/incus:${PATH}" /usr/libexec/incus/incusd --group incus-admin \
    --logfile "${INCUS_DIR}/incusd.log" &
incusd=$!

if incus admin waitready --timeout 60; then
    if [[ ! -e "${INCUS_DIR}/.preseeded" ]]; then
        echo "[environment-incus] setting up incus"
        incus admin init --preseed < /etc/environment-incus/incus-preseed.yaml && touch "${INCUS_DIR}/.preseeded"
    fi
else
    echo "[environment-incus] incus didn't start; see ${INCUS_DIR}/incusd.log" >&2
fi

# Stops the environments cleanly, then the daemon.
stop_incus() {
    incus admin shutdown --timeout 30 2>/dev/null || kill "${incusd}" 2>/dev/null || true
}

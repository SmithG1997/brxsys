# Starts incusd in the background, keeping its state in $INCUS_DIR, and sets it up on its first
# start (incus-preseed.yaml). Sourced by the entrypoints; sets $incusd to the daemon's pid.
#
# incusd needs a privileged container: the manifest requests the privileged permission, and the
# composes run it privileged. Without that it may not start or run environments; the app still
# runs and says so.

export INCUS_DIR="${INCUS_DIR:-/data/incus}"
mkdir -p "${INCUS_DIR}"

# Hands the cgroup controllers on to Incus' containers (cgroup v2), before incusd starts. A cgroup
# with processes of its own can't enable controllers for its children ("no internal processes"),
# so this package container's processes move into a child cgroup first, as docker-in-docker does.
# It must be called init.scope: liblxc puts containers under PID 1's cgroup and strips only a
# trailing init.scope from it. Without this, launching a container hangs for ~10 min and Docker in
# it has no CPU, memory or IO limits. Only in a cgroup namespace of the container's own (Docker's
# default on cgroup v2), where /sys/fs/cgroup is the container's cgroup and not the host's; doing it
# again (e.g. after a restart) changes nothing.
delegate_cgroups() {
    local root=/sys/fs/cgroup
    [[ -f "${root}/cgroup.controllers" ]] || return 0
    local own
    own="$(cat /proc/self/cgroup)"
    if [[ "${own}" != "0::/" && "${own}" != "0::/init.scope" ]]; then
        echo "[environment-incus] not in a cgroup namespace of its own (${own}); containers may not start" >&2
        return 0
    fi
    mkdir -p "${root}/init.scope" || return 0
    # Processes may start meanwhile (e.g. a docker exec), so until none are left, a few times.
    # (cgroupfs files have no size: they're read to see what's in them.)
    local pid procs controllers
    for _ in 1 2 3 4 5; do
        procs="$(cat "${root}/cgroup.procs")"
        [[ -n "${procs}" ]] || break
        for pid in ${procs}; do
            echo "${pid}" > "${root}/init.scope/cgroup.procs" 2>/dev/null || true
        done
    done
    controllers="$(cat "${root}/cgroup.controllers")"
    [[ -n "${controllers}" ]] || return 0
    if ! echo "+${controllers// / +}" > "${root}/cgroup.subtree_control"; then
        echo "[environment-incus] couldn't delegate the cgroup controllers; containers may not start" >&2
    fi
}
delegate_cgroups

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

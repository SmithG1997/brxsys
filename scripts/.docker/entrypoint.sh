#!/bin/sh
set -eu

# Runs as app (1000), the system's default uid, which owns the package's /data and /shared. The
# Docker socket (the docker_host_access permission) has a different gid per host, so its group is
# joined here, then root is dropped.
if [ "$(id -u)" = 0 ]; then
    groups=app
    if [ -S /var/run/docker.sock ]; then
        groups="${groups},$(stat -c %g /var/run/docker.sock)"
    fi
    exec /usr/local/bin/setpriv --reuid=app --regid=app --groups="${groups}" /usr/local/bin/brxsys-scripts "$@"
fi
exec /usr/local/bin/brxsys-scripts "$@"

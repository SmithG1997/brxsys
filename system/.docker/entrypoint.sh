#!/bin/sh
set -eu

# The Docker socket's gid differs per host, so join its group here and drop root, instead of a fixed group_add.
if [ "$(id -u)" = 0 ]; then
    groups=app
    if [ -S /var/run/docker.sock ]; then
        groups="${groups},$(stat -c %g /var/run/docker.sock)"
    fi
    exec /usr/local/bin/setpriv --reuid=app --regid=app --groups="${groups}" /usr/local/bin/brxsys-system "$@"
fi
exec /usr/local/bin/brxsys-system "$@"

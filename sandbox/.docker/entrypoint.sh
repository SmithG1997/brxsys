#!/usr/bin/env bash
set -uo pipefail

source /usr/local/lib/sandbox/incus-start.sh

/usr/local/bin/brxsys-sandbox &
app=$!

stop() {
    trap - TERM INT
    kill "${app}" 2>/dev/null
    stop_incus
    wait
}
trap stop TERM INT

wait "${app}"
status=$?
stop
exit "${status}"

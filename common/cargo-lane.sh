#!/usr/bin/env bash
# usage: cargo-lane.sh <cargo arguments>    (after `source kiln-env.sh <worktree>`)
# Runs cargo in the first free lane. The limits are read from scripts/cargo-lane.conf on EVERY try, so a change reaches waiting calls too:
#   LANES     cargo calls at once
#   MAX_LOAD  no new call starts while the 1-minute load is this or more
#   MAX_ANON  no new call starts while the pool's process memory (GiB) is this or more
#   MIN_FREE  no whole test run (`test` without --test, --lib, --bin or --bins) starts with less than this many GiB free on ${TM_BUILD_DIR:?}
#   PRIORITY  worktree names (wp-NNNN ...) whose calls skip the queue, get four extra lanes and start up to a load of PRIO_LOAD
# The shared jobserver caps the compile jobs over all lanes. A quiet window must hold every lane's lock: scripts/quiet-window.sh.
# Waiters queue on one lock and only its holder looks for a free lane, so nobody is overtaken again and again.
# `fmt` compiles nothing and takes no lane.
set -u
T0=$(date +%s)
: "${CARGO_TARGET_DIR:?source scripts/kiln-env.sh <worktree> first}"
if [ "${1:-}" = fmt ]; then exec cargo "$@"; fi
conf="$(dirname "$(readlink -f "$0")")/cargo-lane.conf"
PRIORITY="" PRIO_LOAD=60; . "$conf"
prio=; case " $PRIORITY " in *" $(basename "$CARGO_TARGET_DIR" | sed 's/^target-//') "*) prio=1;; esac
whole=; [ "${1:-}" = test ] && case " $* " in *" --test "*|*" --lib "*|*" --bin "*|*" --bins "*) ;; *) whole=1;; esac
exec 8>>/run/kiln/cargo-queue6.lock
[ -n "$prio" ] || flock 8
while :; do
  LANES=6 MAX_LOAD=28 MAX_ANON=26 MIN_FREE=70; . "$conf"
  if [ -n "$prio" ]; then LANES=$((LANES + 4)) MAX_LOAD=$PRIO_LOAD; fi
  anon=$(awk '$1=="anon"{printf "%d", $2/2^30}' /run/tm-pool/memory.stat)
  read -r load _ < /proc/loadavg
  free=$(df -BG --output=avail ${TM_BUILD_DIR:?} | tr -dc 0-9)
  if { [ -z "$whole" ] || [ "${free:-0}" -ge "$MIN_FREE" ]; } && [ "${anon:-0}" -lt "$MAX_ANON" ] && [ "${load%.*}" -lt "$MAX_LOAD" ]; then
    for ((n = LANES; n >= 1; n--)); do
      l=cargo$n.lock; [ "$n" = 1 ] && l=cargo.lock
      exec 9>>"/run/kiln/$l"
      if flock -n 9; then
        exec 8>&-
        # waited seconds of every call, for "how long do builds queue" (ephemeral, /run)
        echo "$(date +%s) waited=$(($(date +%s) - T0)) lane=$n load=$load anon=${anon}G free=${free}G $(basename "$CARGO_TARGET_DIR") $*" >>/run/kiln/lane-waits.log 9>&-
        exec cargo "$@"
      fi
    done
    exec 9>&-
  fi
  sleep 2 8>&-
done

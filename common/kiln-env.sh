# source scripts/kiln-env.sh [<kiln checkout or worktree>]   (default: ./kiln of this repo)
# One line for me and every subagent before cargo: toolchain in ${TM_BUILD_DIR:?}, per-checkout target dir
# ${TM_BUILD_DIR:?}/target-<checkout basename>, and the shared jobserver (MAKEFLAGS) via kiln's env.sh.
# Rules: never pass -j, never unset MAKEFLAGS, never bypass the pool.
_KE_REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUSTUP_HOME="${TM_BUILD_DIR:?}/rustup" CARGO_HOME="${TM_BUILD_DIR:?}/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
export KILN_TARGET_ROOT="${TM_BUILD_DIR:?}"
unset CARGO_TARGET_DIR
# Local builds only (not kiln): line tables keep panic/backtrace file:line but drop
# gdb variable info; debug targets were 20-50 GiB each (disk alarms) and links 1.2-1.5 GiB each (OOM).
# Need a real debugger for one case? `CARGO_PROFILE_DEV_DEBUG=2` for that build.
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-line-tables-only}"
# Commit identity: use the GIT_AUTHOR_*/GIT_COMMITTER_* the container env sets.
[ -n "${GIT_AUTHOR_EMAIL:-}" ] || echo "kiln-env: WARNING GIT_AUTHOR_EMAIL not set by the environment" >&2
source "${1:-$_KE_REPO/kiln}/scripts/env.sh"
[ -p "${KILN_JOBSERVER_FIFO:-/run/kiln/jobserver.fifo}" ] || echo "kiln-env: WARNING jobserver not running (scripts/jobserver.sh start)" >&2
unset _KE_REPO

# source this before running cargo.
# Finds a workspace-local Rust toolchain if one exists (./.toolchain in this
# checkout, or ../.toolchain when kiln is a submodule of a wrapper repo);
# otherwise the system rustup is used. Works from git worktrees.
_WS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
_MAIN="$(cd "$(git -C "$_WS" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || echo "$_WS/.git")/.." && pwd)"
# A submodule's common dir is <super>/.git/modules/kiln, so climb to the superproject.
case "$_MAIN" in */.git/modules*) _MAIN="${_MAIN%%/.git/modules*}";; esac
for _cand in "$_WS/.toolchain" "$_MAIN/.toolchain" "$_MAIN/../.toolchain" "${KILN_TOOLCHAIN:-}"; do
  if [ -n "$_cand" ] && [ -d "$_cand/cargo/bin" ]; then
    export RUSTUP_HOME="$_cand/rustup" CARGO_HOME="$_cand/cargo"
    export PATH="$CARGO_HOME/bin:$PATH"
    break
  fi
done
# Build output: inside the workspace (operator rule: keep build state in the
# workspace, not in the container's overlay), ONE target dir PER CHECKOUT
# (`.build/target-<checkout basename>`: the main checkout `kiln` gets
# `target-kiln`, the worktree `.worktrees/wp-058` gets `target-wp-058`).
# A target dir shared between worktrees is unsound: cargo hashes workspace
# members by their path relative to the workspace root, so two checkouts
# produce the same artifact names and overwrite each other's rlibs and
# uplifted binaries mid-build ("can't find crate", a kiln binary from
# another branch). Delete a worktree's dir when the worktree is removed.
# KILN_TARGET_ROOT=<dir> (opt-in) moves the per-checkout dirs elsewhere,
# e.g. next to a wrapper repo: the target dir is then
# `<dir>/target-<checkout basename>`. KILN_BUILD_ROOT is its older name.
# Unset, the default above applies. CARGO_TARGET_DIR overrides both.
_TGT="${KILN_TARGET_ROOT:-${KILN_BUILD_ROOT:-$_MAIN/.build}}/target-$(basename "$_WS")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$_TGT}"
# The GCC 16.1 oracle (`oracle: gcc`, spec/harness.md "GCC oracle"): a
# workspace-local build under .toolchain/gcc-16.1 when there is one; otherwise
# the harness looks for `g++-16` on PATH and skips the comparison without it.
if [ -z "${KILN_GCC:-}" ]; then
  for _cand in "$_WS/.toolchain" "$_MAIN/.toolchain" "$_MAIN/../.toolchain"; do
    if [ -x "$_cand/gcc-16.1/bin/g++-16" ]; then
      export KILN_GCC="$_cand/gcc-16.1/bin/g++-16"
      break
    fi
  done
fi
unset _TGT
unset _WS _MAIN _cand
# The workspace mount (a host bind mount) has dropped rmeta/rlib writes under
# several concurrent pipelined builds ("can't find crate for kiln_ast" in the
# middle of a clean build; a retry at -j 8 passed). Cap the jobs and disable
# pipelining so a dependent rustc never starts before the artifact is fully
# written. Override either with the same variables.
# Shared jobserver (helper `scripts/jobserver.sh`, started by provision.sh):
# when its fifo is live, cargo and rustc draw parallelism tokens from the ONE
# pool shared by every checkout on the box instead of a per-process -j, so
# concurrent agents cannot over-commit memory. CARGO_BUILD_JOBS is left unset
# then (cargo ignores it when it inherits a jobserver); it is the fallback.
# A managed job server gives each build a terminal device instead of the one
# fifo. KILN_JOBSERVER_FIFO may name one, and one that MAKEFLAGS names already
# (this shell runs under such a server) stays, with the rest of MAKEFLAGS.
_js_terminal() { [ -c "$1" ] && (exec 9<> "$1" && [ -t 9 ]) 2> /dev/null; }
_JSF="${KILN_JOBSERVER_FIFO:-/run/kiln/jobserver.fifo}" _JSI=""
case "${MAKEFLAGS:-}" in
  *--jobserver-auth=fifo:*) _JSI="${MAKEFLAGS##*--jobserver-auth=fifo:}"; _JSI="${_JSI%% *}" ;;
esac
if [ -n "${KILN_NO_JOBSERVER:-}" ]; then
  export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}"
elif [ -z "${KILN_JOBSERVER_FIFO:-}" ] && _js_terminal "$_JSI"; then
  unset CARGO_BUILD_JOBS
elif [ -p "$_JSF" ] || _js_terminal "$_JSF"; then
  export MAKEFLAGS="--jobserver-auth=fifo:$_JSF"
  unset CARGO_BUILD_JOBS
else
  export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}"
fi
unset _JSF _JSI
unset -f _js_terminal
export CARGO_BUILD_PIPELINING="${CARGO_BUILD_PIPELINING:-false}"

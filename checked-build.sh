#!/bin/bash
# checked-build.sh WORKTREE OUTDIR: an OPTIMIZED kiln++ that keeps debug assertions and overflow checks, for test suites, sweeps and probe grids.
# Measured 2026-12-24 (WP-5913's head, x86_64): suite of 191 tests 22 CPU s (dev 106), keys sweep of 187 tests 17 (dev 171), same results; build ~20 CPU min, 1 GB.
# NOT for comparing costs with a release main (use --release there: assertions cost instructions) and not where a test is about the dev build itself.
set -e
. "$(dirname "$(readlink -f "$0")")/env.sh"
W=$1; O=$2; [ -d "$W" ] && mkdir -p "$O"
cd "$W"; export CARGO_TARGET_DIR="$KILN_BUILD/target-$(basename "$PWD")"
[ -z "$(git status --porcelain --untracked-files=no)" ] || echo "note: uncommitted changes are in this build" >&2
sha=$(git rev-parse --short=12 HEAD)
KILN_GIT_SHA=$sha CARGO_INCREMENTAL=0 CARGO_PROFILE_HARNESS_DEBUG_ASSERTIONS=true CARGO_PROFILE_HARNESS_OVERFLOW_CHECKS=true CARGO_PROFILE_HARNESS_DEBUG=line-tables-only \
  $KILN_RUN cargo build --profile harness -p kiln_driver --bins
cp -L "$CARGO_TARGET_DIR/harness/kiln++" "$O/kiln++.new"; mv "$O/kiln++.new" "$O/kiln++"; echo "$sha" > "$O/sha"
echo 'int x;' > "$O/empty.cpp"; "$O/kiln++" -fsyntax-only "$O/empty.cpp" && echo "checked build of $sha: $O/kiln++"

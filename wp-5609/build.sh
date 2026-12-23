#!/bin/bash
# build.sh <worktree basename> <outdir>: one release kiln build under one lock hold, then copy.
set -e
wt=$B/worktrees/$1; out=$2
source $LEAD/scripts/kiln-env.sh $wt
cd $wt
a=$(awk '/^anon /{print int($2/1048576)}' /run/tm-pool/memory.stat)
while [ $a -gt 26000 ]; do sleep 20; a=$(awk '/^anon /{print int($2/1048576)}' /run/tm-pool/memory.stat); done
echo "wait-lock $(date +%T) anon ${a}M head $(git rev-parse --short HEAD) dirty $(git status --porcelain -uno | wc -l)"
$LEAD/scripts/cargo-lane.sh build --release --bin kiln
echo "built $(date +%T)"
td=${CARGO_TARGET_DIR:-$B/target-$1}
mkdir -p $out; cp $td/release/kiln $out/kiln.tmp; mv $out/kiln.tmp $out/kiln; ln -sfn kiln $out/kiln++
$out/kiln++ --version
echo "DONE $(date +%T)"

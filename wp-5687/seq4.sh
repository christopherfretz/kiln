#!/usr/bin/env bash
# One cargo call at a time, after seq2 (xt, doc). Everything on the final commit.
cd $B/wp-5687-probes
while [ ! -e seq2.done ]; do sleep 3; done
./lane.sh lints2 xtask ci --step lints
./lane.sh rel4 build --release -p kiln_driver --bins
grep -q '^rc=0' rel4.log || { echo "release build failed" > seq4.done; exit 1; }
mkdir -p h2 && cp $B/target-wp-5687/release/kiln++ h2/kiln++ && git -C $B/worktrees/wp-5687 rev-parse HEAD > h2/sha
K=$B/wp-5687-probes/h2/kiln++
KILN_ORACLE=19 nice -n 15 ./lane.sh c19 xtask test --compiler $K tests/conformance
nice -n 15 ./lane.sh g22 xtask test --compiler $K tests/conformance/written_refs
KILN_STATIC_INIT_FACTS=1 nice -n 15 ./lane.sh cg xtask test --compiler $K tests/codegen
KILN_STATIC_INIT_FACTS=1 nice -n 15 ./lane.sh cfacts xtask test --compiler $K tests/conformance
./lane.sh drv test -p kiln_driver --no-fail-fast
./lane.sh ws test --workspace --exclude xtask --exclude kiln_driver --no-fail-fast
echo done > seq4.done

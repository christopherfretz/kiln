#!/usr/bin/env bash
cd $B/wp-5687-probes
while [ ! -e seq2.done ]; do sleep 3; done
K=$B/wp-5687-probes/h1/kiln++
KILN_STATIC_INIT_FACTS=1 nice -n 15 ./lane.sh cg xtask test --compiler $K tests/codegen
KILN_STATIC_INIT_FACTS=1 nice -n 15 ./lane.sh cfacts xtask test --compiler $K tests/conformance
KILN_ORACLE=19 nice -n 15 ./lane.sh c19 xtask test --compiler $K tests/conformance
./lane.sh drv test -p kiln_driver --no-fail-fast
./lane.sh ws test --workspace --exclude xtask --exclude kiln_driver --no-fail-fast
echo done > seq3.done

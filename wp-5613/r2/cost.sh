#!/bin/bash
# cost.sh: instructions:u of the all-headers unit, 3 runs interleaved, not niced
cd $B/wp-5613-probes/units; M=$B/bin/main-15068a2d8/kiln++; H=$B/wp-5613-probes/r2/final/kiln++
for i in 1 2 3; do for v in off keys; do x=; [ $v = keys ] && x="-fkiln-written-ref-keys"; for b in M H; do
 n=$(perf stat -x, -e instructions:u -- ${!b} --target=x86_64-unknown-linux-gnu -std=c++23 -fsyntax-only -w $x gnu_all.cpp 2>&1 >/dev/null | grep instructions | cut -d, -f1); echo "$v $b $i $n"; done; done; done

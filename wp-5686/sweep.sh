#!/bin/bash
# goldens, keys sweep, census, extents of WP-5686 with the optimised build h2; waits for post6 (process limit)
P=$B/wp-5686-probes; O=$B/wp-5685-probes; T=h2; K=$P/h2/kiln++; X=$P/h2/xtask
while pgrep -x post6.sh >/dev/null; do sleep 10; done
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5685-mut >/dev/null; cd $B/worktrees/wp-5685-mut; ulimit -v 8388608
export KILN_GCC=$B/gcc16/usr/local/bin/g++
for b in "" "--bmi-kind 1" "--bmi-kind 2"; do nice -n 15 $X test $b --compiler $K tests/conformance/written_refs > $P/$T-gold${b: -1}.log 2>&1; echo "gold[$b] rc=$? $(tail -1 $P/$T-gold${b: -1}.log)"; done
KILN_REQUIRE_GCC=1 KILN_CXX19_KILN=$K nice -n 15 $X test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance/written_refs > $P/$T-ksweep.log 2>&1; echo "keys sweep rc=$? $(tail -1 $P/$T-ksweep.log)"
KILN_LLVM_DIR=$B/llvm22cxx19 nice -n 15 $X written-refs census --check --verify --suite conformance --compiler $K > $P/$T-census.log 2>&1; echo "census rc=$? $(tail -1 $P/$T-census.log)"
nice -n 15 $X extents --kiln $K > $P/$T-extents.log 2>&1; echo "extents rc=$? $(head -1 $P/$T-extents.log)"
sed "s#$B/bin/main-301d44dbb/kiln++#$O/hc1/kiln++#; s#('c1',P+'/hc1/kiln++')#('c1',P+'/h3/kiln++')#; s#('new',P+'/h3/kiln++')#('new','$K')#" $O/ic.py > $P/ic.py
python3 $P/ic.py > $P/ic.txt 2>&1; echo "ic rc=$?"

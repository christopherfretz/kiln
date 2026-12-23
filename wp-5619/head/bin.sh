#!/bin/bash
# bin.sh <gate names...> : binary gates on bin-final, one after another (log gates-final.log)
P=$B/wp-5619-probes; W=$B/worktrees/wp-5619; cd $W; L=$P/gates-final.log
source $LEAD/scripts/kiln-env.sh $W >/dev/null 2>&1
K=$P/bin-final/kiln++; X=$P/bin-final/xtask; M=$B/bin/main-15068a2d8/kiln++
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 KILN_CXX19_KILN=$K; C19=$LEAD/scripts/kiln-cxx19.sh
for n in "$@"; do case $n in
 steps|dumps|ir) c=($P/head/$n.sh $M $K);;
 ir-cmp) c=(env "PAT=operator(<=>|==).*default" $P/head/ir.sh $M $K);;
 held22) c=(python3 $P/head/held.py $K 22);; held19) c=(python3 $P/head/held.py $K 19);;
 refs) c=($X test --compiler $K tests/conformance/written_refs);;
 refs19) c=($X test --compiler $C19 tests/conformance/written_refs);;
 refs-bmi1) c=($X test --compiler $K --bmi-kind 1 tests/conformance/written_refs);;
 refs-bmi2) c=($X test --compiler $K --bmi-kind 2 tests/conformance/written_refs);;
 keys) c=($X test --compiler $C19 --written-ref-keys-sweep tests/conformance/written_refs);;
 census) c=(env KILN_LLVM_DIR=$B/llvm22cxx19 $X written-refs census --check --verify --suite conformance --compiler $K);;
 expand) c=($X test --compiler $K tests/conformance/stmt.expand tests/conformance/meta.define.static);;
 corpus) c=($X test --compiler $K);;
 corpus-h) c=($X test --compiler $P/bin-harness/kiln++);;
 esac; t=$SECONDS; nice "${c[@]}" > $P/f-$n.log 2>&1; r=$?; echo "$(date +%T) $n: rc=$r $((SECONDS-t))s; $(tail -2 $P/f-$n.log | tr '\n' ' ' | cut -c1-400)" >> $L; done

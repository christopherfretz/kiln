#!/bin/bash
# runmut.sh <mutant...>: runs the test binaries of the mutant tree with KILN_MUT; result lines in ${OUT:-mutants.txt}
P=$B/wp-5560-probes; M=$B/wp-5560-mut; T=$B/target-wp-5560-mut/debug; ulimit -v 16777216
bin(){ grep -o "($B/target-wp-5560-mut/debug/deps/$1-[0-9a-f]*)" $P/mutbuild.log | tail -1 | tr -d '()'; }
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
for m in "$@"; do export KILN_MUT=$m; [ $m = none ] && export KILN_MUT=
 fails=
 run(){ local n=$1 c=$2; shift 2; (cd $M/crates/$c && nice -n 15 timeout 900 $(bin $n) --test-threads 8 "$@") > $P/mut-acc/$m-$n.log 2>&1; local rc=$?; grep -q "^test result" $P/mut-acc/$m-$n.log || fails+=" $n:NORESULT(rc=$rc)"; fails+=$(grep '^test .*\.\.\. FAILED' $P/mut-acc/$m-$n.log | awk -v n=$n '{printf " %s::%s", n, $2}'); }
 run reflect_operand_refs kiln_parse
 [ -n "$ACC" ] && run written_refs_accounting kiln_parse every_reflection a_dependent route_presence routes_and
 run ns_requal kiln_driver wp5560
 run ns_requal_in_place kiln_driver wp4800 wp5560
 (cd $M && nice -n 15 $T/xtask test --compiler $T/kiln++ tests/conformance/written_refs/reflect-operand*.cpp tests/conformance/expr.reflect/operand-refs-consteval-block.cpp) > $P/mut-acc/$m-conf.log 2>&1
 grep -q "^test result" $P/mut-acc/$m-conf.log || fails+=" conf:NORESULT"
 fails+=$(grep -oE '^FAIL[^ ]* +[^ ]+' $P/mut-acc/$m-conf.log | awk '{n=split($2,a,"/"); printf " golden:%s", a[n]}')
 echo "$m =>${fails:- SURVIVED}" >> $P/${OUT:-mutants.txt}
done; echo DONE >> $P/${OUT:-mutants.txt}

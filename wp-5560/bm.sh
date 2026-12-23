#!/bin/bash
# bm.sh: builds the mutant tree, one test binary per call
source $LEAD/scripts/kiln-env.sh $B/wp-5560-mut
cd $B/wp-5560-mut; L=$LEAD/scripts/cargo-lane.sh; log=$B/wp-5560-probes/mutbuild.log; : > $log
for a in "build --bins -p kiln_driver" "build -p xtask" "test --no-run -p kiln_parse --test reflect_operand_refs" "test --no-run -p kiln_parse --test written_refs_accounting" "test --no-run -p kiln_driver --test ns_requal" "test --no-run -p kiln_driver --test ns_requal_in_place" "test --no-run -p kiln_driver --test reflected_entity" "test --no-run -p kiln_driver --test written_refs_carry"; do $L $a >> $log 2>&1; echo "rc=$? $a" >> $log; done; echo ALLDONE >> $log

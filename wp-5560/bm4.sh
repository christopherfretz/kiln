#!/bin/bash
source $LEAD/scripts/kiln-env.sh $B/wp-5560-mut
cd $B/wp-5560-mut; L=$LEAD/scripts/cargo-lane.sh; log=$B/wp-5560-probes/mutbuild4.log; : > $log
for a in "build --bins -p kiln_driver" "test --no-run -p kiln_parse --test reflect_operand_refs"; do $L $a >> $log 2>&1; echo "rc=$? $a" >> $log; done; echo ALLDONE >> $log

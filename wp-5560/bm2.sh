#!/bin/bash
while [ -d /proc/$1 ]; do sleep 2; done
source $LEAD/scripts/kiln-env.sh $B/wp-5560-mut
cd $B/wp-5560-mut; L=$LEAD/scripts/cargo-lane.sh; log=$B/wp-5560-probes/mutbuild.log
for a in "test --no-run -p kiln_driver --test ns_requal" "test --no-run -p kiln_driver --test ns_requal_in_place"; do $L $a >> $log 2>&1; echo "rc=$? $a" >> $log; done; echo ALLDONE2 >> $log

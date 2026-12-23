#!/bin/bash
B=$B/wp-5560-probes/b.sh
$B b3.log build --bins -p kiln_driver -p xtask
X=$B/target-wp-5560/debug/xtask
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5560
cd $B/worktrees/wp-5560
$X test --update tests/conformance/written_refs/reflect-operand > $B/wp-5560-probes/conf-new.log 2>&1; echo "rc=$?" >> $B/wp-5560-probes/conf-new.log
$X test tests/conformance/written_refs > $B/wp-5560-probes/conf.log 2>&1; echo "rc=$?" >> $B/wp-5560-probes/conf.log

#!/bin/bash
P=$B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 3; done
$P/b.sh fin/t-ops.log test -p kiln_parse --no-fail-fast --test reflect_operand_refs
$P/b.sh fin/bins.log build --bins -p kiln_driver -p xtask
mkdir -p $P/bin/final; cp $B/target-wp-5560/debug/kiln++ $B/target-wp-5560/debug/kiln $B/target-wp-5560/debug/xtask $P/bin/final/
echo done > $P/fin/t5.done

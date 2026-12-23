#!/bin/bash
P=$B/wp-5686-probes
$P/b.sh h2.log build --profile harness -p kiln_driver -p xtask --bins || exit 1
mkdir -p $P/h2; cp -L $B/target-wp-5685-mut/harness/kiln++ $P/h2/kiln++; cp -L $B/target-wp-5685-mut/harness/xtask $P/h2/xtask; tail -1 $P/h2.log
bash $P/ws.sh a rest kiln_parse kiln_codegen xtask kiln_driver

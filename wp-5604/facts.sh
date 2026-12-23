#!/bin/bash
# facts.sh KILN list outdir : for each unit the summary's trace with the option off (.off) and on (.on)
K=$1; L=$2; O=$3; mkdir -p $O
while IFS=$'\t' read -r n a; do
 KILN_STARTUP_TRACE=1 $K $a -fkiln-dump-startup-summary >$O/$n.off.sum 2>$O/$n.off
 KILN_STARTUP_TRACE=1 $K $a -fkiln-static-init-facts -fkiln-dump-startup-summary >$O/$n.on.sum 2>$O/$n.on
done < $L

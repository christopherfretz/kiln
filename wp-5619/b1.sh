P=$B/wp-5619-probes
$P/cl.sh r-lints.log xtask ci --step lints >/dev/null 2>&1
$P/cl.sh r-bin.log build -p kiln_driver --bin kiln >/dev/null 2>&1
$P/cl.sh r-binx.log build -p xtask >/dev/null 2>&1

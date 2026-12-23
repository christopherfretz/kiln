#!/usr/bin/env bash
L=$B/wp-5687-probes/lane.sh
$L t3 test -p kiln_driver --lib
$L t4 test -p kiln_driver --test startup_facts --test static_init_facts --no-fail-fast
$L t5 test -p kiln_abi --lib startup
$L rel2 build --release -p kiln_driver --bin kiln --example startup_cost
echo done > $B/wp-5687-probes/seq1.done

#!/bin/bash
P=$B/wp-5560-probes
$P/b.sh t1.log test -p kiln_driver --test ns_requal -- wp5560
$P/b.sh t2.log test -p kiln_driver --test ns_requal_in_place -- driver_forwarder wp5560 wp4800

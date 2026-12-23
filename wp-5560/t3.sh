#!/bin/bash
P=$B/wp-5560-probes
while [ -d /proc/$1 ]; do sleep 2; done
$P/b.sh t3.log test -p kiln_driver --test ns_requal -- wp5560
$P/b.sh t4.log test -p kiln_driver --test ns_requal_in_place -- driver_forwarder wp5560 wp4800

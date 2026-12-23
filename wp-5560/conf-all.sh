#!/bin/bash
P=$B/wp-5560-probes; ulimit -v 16777216
nice -n 15 $P/conf.sh cf-refl.log tests/conformance/expr.reflect tests/conformance/basic.splice tests/conformance/dcl.type.splice tests/conformance/expr.prim.splice tests/conformance/namespace.udir
nice -n 15 $P/conf.sh cf-wr.log tests/conformance/written_refs
nice -n 15 $P/conf.sh cf-b1.log --bmi-kind 1 tests/conformance/written_refs
nice -n 15 $P/conf.sh cf-b2.log --bmi-kind 2 tests/conformance/written_refs
echo done > $P/cf-done

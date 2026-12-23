#!/bin/bash
# gates.sh <prefix> [names]: one test binary per cargo call
P=$1; shift; ONLY=" $* "; B=$B/wp-5560-probes/b.sh
: > $B/wp-5560-probes/$P-sum.log
g(){ n=$1; shift; [ "$ONLY" = "  " ] || [[ "$ONLY" == *" $n "* ]] || return; $B $P-$n.log "$@"; echo "$n $(tail -1 $B/wp-5560-probes/$P-$n.log) $(grep -c '^test .*FAILED' $B/wp-5560-probes/$P-$n.log) failed" >> $B/wp-5560-probes/$P-sum.log; }
g ops test -p kiln_parse --no-fail-fast --test reflect_operand_refs --test written_refs_accounting --test ns_qual_lookup
g join test -p kiln_parse --no-fail-fast --test reflect_operand_refs --test written_refs_accounting -- an_ every_r a_ routes_and route_presence
g cutrows test -p kiln_driver --test front_end_cut_rows
g inplace test -p kiln_driver --test ns_requal_in_place
g requal test -p kiln_driver --test ns_requal
g carry test -p kiln_driver --test written_refs_carry
g pch test -p kiln_driver --test pch_snapshot
g bmi test -p kiln_driver --test modules_bmi
g dlib test -p kiln_driver --lib
g sema test -p kiln_sema --lib
g ast test -p kiln_ast
g xtask test -p xtask
g parse test -p kiln_parse --no-fail-fast
g lints xtask ci --step lints
g driver test -p kiln_driver --no-fail-fast --test written_refs_outcome --test written_ref_keys
g ecost test -p kiln_entry_cost --no-fail-fast
g refl test -p kiln_driver --test reflected_entity

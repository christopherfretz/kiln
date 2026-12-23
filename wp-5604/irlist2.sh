#!/bin/bash
# irlist.sh list : name clang-version ir.py result
while IFS=$'\t' read -r n a; do for c in 19 22; do echo "$n $c $(python3 $B/wp-5604-probes/ir2.py clang++-$c ${a/-fsyntax-only/} 2>&1 | tail -1)"; done; done < $1

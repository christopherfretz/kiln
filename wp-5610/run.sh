#!/bin/bash
# run.sh <label> <std> <compiler + flags...>
label=$1 std=$2; shift 2; P=$B/wp-5610-probes; o=$P/out/$label.$std; mkdir -p $o; export o std P
one(){ n=$1; shift; if [ -n "$SYN" ]; then if "$@" -std=$std -c -o $o/$n.o $P/t/$n.cpp >$o/$n.log 2>&1; then rm -f $o/$n.o; r=ok; grep -q "warning:" $o/$n.log && r=okw; echo "$n $r"; else grep -q panicked $o/$n.log && echo "$n CRASH" || echo "$n REJ"; fi; return; fi; if "$@" -std=$std $P/t/$n.cpp -o $o/$n.exe >$o/$n.log 2>&1; then $o/$n.exe; r="$?"; rm -f $o/$n.exe; grep -q "warning:" $o/$n.log && r="${r}w"; echo "$n $r"; else grep -q panicked $o/$n.log && echo "$n CRASH" || echo "$n REJ"; fi; }
export -f one
cut -d' ' -f2 $P/${ROWS:-rows.txt} | xargs -P6 -I{} bash -c 'one "$@"' _ {} "$@" | sort > $P/out/$label.$std.${SFX:-txt}

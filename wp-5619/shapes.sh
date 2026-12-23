#!/bin/bash
# shapes.sh [form]: per shape and level, the initialized variables of function bodies that no statement holds
K=$B/wp-5619-probes/bin2/kiln++; cd $B/wp-5619-probes/shapes
for f in *.cpp; do for lv in 22 19; do rm -f $T/uh.txt; KILN_X5619=$1 KILN_UNHELD=$T/uh.txt $K -std=c++26 --target=x86_64-unknown-linux-gnu -w -fclang-compat=$lv -fsyntax-only $f >/dev/null 2>$T/uh.err; rc=$?
 s=$(grep '^UNHELD	' $T/uh.txt | awk -F'\t' '{print $4" "$2}' | sort | uniq -c | awk '{printf "%s:%s x%s; ",$2,$3,$1}'); t=$(grep TOTAL $T/uh.txt | cut -f2-5 | tr '\t' ' ')
 echo "$f @$lv rc=$rc | ${s:-none} | $t"; done; done

#!/bin/bash
# units.sh <bin> <tag> [ENV=..]: keys dumps of the all-headers units
B=$1; T=$2; shift 2; for e in "$@"; do export "$e"; done; export B T; cd $B/wp-5613-probes
u(){ IFS=: read n src std lvl x <<<"$1"; o=units/$n.$std.$lvl.$T; $B --target=x86_64-unknown-linux-gnu $x -std=$std -fsyntax-only -w -fclang-compat=$lvl -fkiln-written-ref-keys -fkiln-dump-written-refs units/$src > $o.dump 2>$o.err; echo "$n $std $lvl rc=$? lines=$(wc -l <$o.dump) keys=$(grep -c '^keys.* rows=' $o.dump)"; }
export -f u
for std in c++20 c++23; do for l in 22 19; do echo "gnu14:gnu_all.cpp:$std:$l:"; echo "L22:lcx_all.cpp:$std:$l:-stdlib=libc++"; echo "L19:lcx_all.cpp:$std:$l:-nostdinc++ -isystem/usr/lib/llvm-19/include/c++/v1"; done; done | xargs -P 4 -d '\n' -I{} bash -c 'u "{}"' | sort

#!/bin/bash
# measure.sh <kiln++>: walker-independent comparisons of the forms on the shape files
K=$1; cd $B/wp-5619-probes; T="-std=c++26 --target=x86_64-unknown-linux-gnu -w"
for lv in 22 19; do for x in a c; do
 for fl in "-fsyntax-only -fdump-ast" "-fsyntax-only -fdump-ast=implicit" "-fsyntax-only -fkiln-dump-written-refs -fkiln-written-ref-keys" "-fsyntax-only -fkiln-dump-odr-uses" "-fsyntax-only -fkiln-dump-expr-extents" "-fsyntax-only -fkiln-dump-cfg" "-O0 -S -emit-llvm -o -"; do
  n=0; l=; for f in shapes/*.cpp rf.cpp; do KILN_X5619= $K $T -fclang-compat=$lv $fl $f >$T/m1 2>&1; KILN_X5619=$x $K $T -fclang-compat=$lv $fl $f >$T/m2 2>&1; cmp -s $T/m1 $T/m2 || { n=$((n+1)); l="$l $(basename $f .cpp | cut -c1-2)(+$(diff $T/m1 $T/m2 | grep -c '^>')-$(diff $T/m1 $T/m2 | grep -c '^<'))"; }; done
  echo "level=$lv form=$x [$fl] differ=$n:$l"
 done; done; done

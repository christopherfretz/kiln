#!/bin/bash
# cmpd.sh <prog> [flags]: main and f1 (or $K) against clang, both levels, diagnostics
f=$1; shift; K=${K:-$B/wp-5610-probes/bin/f1/kiln++}
for l in 22 19; do clang++-$l -std=c++20 -ferror-limit=0 -fsyntax-only "$@" $f.cpp 2>&1 | grep -E ': (error|warning|note)' > cl; for b in main new; do B=$B/bin/main-15068a2d8/kiln++; [ $b = new ] && B=$K; $B -std=c++20 -ferror-limit=0 -fclang-compat=$l -fsyntax-only "$@" $f.cpp 2>&1 | grep -E ': (error|warning|note)|internal' > k.$b; done; echo "== $f $l: clang=main:$(cmp -s cl k.main && echo same || echo DIFF) clang=new:$(cmp -s cl k.new && echo same || echo DIFF)"; diff cl k.main | cut -c1-200| head -${N:-8}; cmp -s cl k.new || { echo "-- new"; diff cl k.new | cut -c1-200| head -${N:-8}; }; done

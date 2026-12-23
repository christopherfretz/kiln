#!/bin/bash
# dumps.sh <base kiln++> <head kiln++> : the dumps of every shape file, base against head, at both levels.
B=$(realpath "$1"); H=$(realpath "$2"); cd $B/wp-5619-probes; T="-std=c++26 --target=x86_64-unknown-linux-gnu -w -fsyntax-only"; O=$(mktemp -d); bad=0
for L in 22 19; do for fl in "-fdump-ast" "-fdump-ast=implicit" "-fkiln-dump-written-refs -fkiln-written-ref-keys" "-fkiln-dump-odr-uses" "-fkiln-dump-expr-extents" "-fkiln-dump-stmt-extents" "-fkiln-dump-cfg"; do
  n=0; l=; for f in shapes/*.cpp rf.cpp; do "$B" $T -fclang-compat=$L $fl "$f" >"$O/b" 2>&1; "$H" $T -fclang-compat=$L $fl "$f" >"$O/h" 2>&1; cmp -s "$O/b" "$O/h" || { n=$((n+1)); l="$l $(basename "$f")"; bad=1; }; done
  echo "level=$L [$fl] differ=$n$l"; done; done; rm -f "$O/b" "$O/h"; rmdir "$O"; exit $bad

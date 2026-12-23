#!/bin/bash
# steps.sh <base kiln++> <head kiln++> [worktree] : -fconstexpr-stats (evaluations, steps, calls) base against head, of
# the stress test and of every shape file. Differences are printed; shape 20 is expected to do 2 trial evaluations fewer.
B=$(realpath "$1"); H=$(realpath "$2"); W=${3:-$B/worktrees/wp-5619}; T="-std=c++26 --target=x86_64-unknown-linux-gnu -w -fsyntax-only -fconstexpr-stats"; O=$(mktemp -d)
S=$W/tests/stress/expansion-iterating-user-iterator.cpp
for K in "$B" "$H"; do "$K" $T "$S" 2>&1 | grep -iE "evaluations|steps" | head -3; done
n=0; for f in "$S" $B/wp-5619-probes/shapes/*.cpp; do for L in 22 19; do n=$((n+1))
  "$B" $T -fclang-compat=$L "$f" >"$O/b" 2>&1; "$H" $T -fclang-compat=$L "$f" >"$O/h" 2>&1
  sed -i "s, wall-us=[0-9]*,," "$O/b" "$O/h"
  cmp -s "$O/b" "$O/h" || { echo "differs: $(basename "$f") level=$L"; diff "$O/b" "$O/h" | head -8 | cut -c1-200; }
done; done; echo "runs=$n"; rm -f "$O/b" "$O/h"; rmdir "$O"

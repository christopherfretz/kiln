#!/bin/bash
# after the merged build: programs, coordinator's importer programs, the base package's table and my own tests
cd $B/wp-5606-probes; while kill -0 260620 2>/dev/null; do sleep 5; done
[ -x bin/kiln-mg ] || { echo "no binary"; tail -40 logs/build-mg.log; exit 1; }
ln -sfn ../kiln-mg bin/m/kiln++; K=$PWD/bin/mg/kiln++
python3 ptab.py $K
for l in 22 19; do bash late/mrg/ice.sh "$K -fclang-compat=$l"; done | sed 's/.*compat/compat/'
$K --target=x86_64-unknown-linux-gnu -std=c++20 -w -O0 -S -emit-llvm $B/worktrees/wp-5606/tests/codegen/late_definition_locals.cpp -o - | sed -n '/^define.*u_bound/,/^}/p' | grep -E "define|sub i64|store"
g(){ n=$1; shift; TAIL=1 ./cargo.sh g-$n.log "$@" >/dev/null; echo "== $n: $* => $(tail -1 logs/g-$n.log)"; grep -E "^test |^test result|^error" logs/g-$n.log | grep -v "\.\.\. ok" | head -20; }
g mg-late test -p kiln_driver --test late_definition_locals
g mg-init test -p kiln_driver --test late_definition_init
g mg-ir22 test -p kiln_codegen --test ir_vs_clang

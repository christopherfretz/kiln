#!/bin/bash
# exposure counter on the final code: patch in the worktree, build, RESTORE the source, count
cd $B/wp-5606-probes; until grep -q ALLDONE logs/gates7.sum; do sleep 3; done
W=$B/worktrees/wp-5606; [ -z "$(git -C $W status --short)" ] || { echo "worktree not clean, not patched"; exit 1; }
(cd $W && python3 $B/wp-5606-probes/counter2.patch.py)
./cargo.sh build-cnt.log build --profile harness -p kiln_driver --bin kiln | tail -3
git -C $W checkout -- crates/kiln_codegen/src/fold.rs; echo "tree after restore: [$(git -C $W status --short)]"
grep -q "^rc=0" logs/build-cnt.log || exit 1
mkdir -p bin/cnt; cp $B/target-wp-5606/harness/kiln bin/kiln-cnt; ln -sf ../kiln-cnt bin/cnt/kiln++
echo "constexpr int f(int); int g(){ const int v=f(0); return v; } constexpr int f(int){ return 30; }" > late/ctl_moved.cpp
echo "control: $(KILN_WP5606=1 bin/cnt/kiln++ -std=c++20 -w -S -emit-llvm -o /dev/null late/ctl_moved.cpp 2>&1 | grep WP5606)"
KILN=$PWD/bin/cnt/kiln++ ./count.sh $PWD/late/cnt; wc -l late/cnt.summary
sed -E 's/^[^ ]+ //' late/cnt.summary | sort | uniq -c
cat late/cnt/*.log | grep -oE "WP5606 (MOVED|SAME|STATE [a-z-]+)" | sort | uniq -c

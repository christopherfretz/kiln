#!/bin/bash
# build on the merge of 83f6c2f1c, programs, cost, then IR sweeps; no gates
cd $B/wp-5606-probes; echo "HEAD $(git -C $B/worktrees/wp-5606 rev-parse HEAD) [$(git -C $B/worktrees/wp-5606 status --short)]"
./cargo.sh build-f.log build --profile harness -p kiln_driver --bin kiln | tail -1; grep -q '^rc=0' logs/build-f.log || exit 1
cp $B/target-wp-5606/harness/kiln bin/kiln-g; mkdir -p bin/g; ln -sfn ../kiln-g bin/g/kiln++; ln -sfn ../kiln-g bin/f/kiln++; ln -sfn ../kiln-g bin/m/kiln++; echo BUILT
K=$PWD/bin/g/kiln++; W=$B/wp-5584-probes/c2n/kiln++
for f in main:$PWD/bin/main/kiln++ w:$W; do python3 cost.py ${f#*:} $K logs/cost2-${f%%:*}.tsv 3 final.units > logs/cost2-${f%%:*}.txt; echo "COST ${f%%:*} vs mine"; cat logs/cost2-${f%%:*}.txt; done
echo COSTDONE; ulimit -v 8388608
nice -n 15 python3 ptab.py $K; (cd late/enum; nice -n 15 python3 gen.py $K | head -3); nice -n 15 python3 late/ub/../ub/gen.py $K 2>/dev/null | tail -1
for n in auto stat stat2 sref; do $K --target=x86_64-unknown-linux-gnu -std=c++20 -w -O0 late/shr/$n.cpp -o late/shr/a.x && echo "$n $(late/shr/a.x)"; done
for l in 22 19; do bash late/mrg/ice.sh "$K -fclang-compat=$l"; done | sed 's/.*compat/compat/'
nice -n 15 ./irdiff.sh $K g > logs/irdiff-g.txt; diff logs/irdiff-f.txt logs/irdiff-g.txt && echo "irdiff as before"
nice -n 15 ./hdrsup.sh; ./rerun-sweeps.sh; echo MRG2DONE

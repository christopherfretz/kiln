#!/bin/bash
# chain.sh: the whole gate set on the committed head; long. Summaries: gates1.sum gates4.sum gates2.sum, chain.out
cd $B/wp-5606-probes; W=$B/worktrees/wp-5606; H=$(git -C $W rev-parse HEAD); echo "HEAD $H [$(git -C $W status --short)]"
./cargo.sh build-f.log build --profile harness -p kiln_driver --bin kiln | tail -1; grep -q '^rc=0' logs/build-f.log || exit 1
cp $B/target-wp-5606/harness/kiln bin/kiln-f; mkdir -p bin/f; ln -sfn ../kiln-f bin/f/kiln++; ln -sfn ../kiln-f bin/m/kiln++; echo BUILT
K=$PWD/bin/f/kiln++; python3 ptab.py $K; (cd late/enum; python3 gen.py $K | head -8)
for l in 22 19; do bash late/mrg/ice.sh "$K -fclang-compat=$l"; done | sed 's/.*compat/compat/'
./late-ub.sh $K | tail -30; ./gates1.sh; ./gates4.sh; ./gates2.sh; echo GATESDONE

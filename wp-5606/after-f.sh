#!/bin/bash
# without cargo, on the final binary: corpus gates, my share of the IR, cost, whole-corpus keys sweep
cd $B/wp-5606-probes; until grep -q "^BUILT" logs/chain.out; do sleep 5; done
K=$PWD/bin/f/kiln++; W=$B/wp-5584-probes/c2n/kiln++
python3 cost.py bin/main/kiln++ $K logs/cost-main-f.tsv 3 final.units > logs/cost-main-f.txt; echo "COST main vs mine"; cat logs/cost-main-f.txt
python3 cost.py $W $K logs/cost-w-f.tsv 3 final.units > logs/cost-w-f.txt; echo "COST WP-5584 vs mine"; cat logs/cost-w-f.txt
python3 cost.py bin/main/kiln++ $K logs/nc-main-f.tsv 1 nc.units; python3 cost.py $W $K logs/nc-w-f.tsv 1 nc.units
echo COSTDONE
./rerun-sweeps.sh
echo IRSWEEPDONE
./irdiff.sh $K f > logs/irdiff-f.txt; echo "irdiff: same $(grep -o ':same' logs/irdiff-f.txt | wc -l)"; diff logs/irdiff-mg.txt logs/irdiff-f.txt && echo "as before"
ulimit -v 8388608; nice -n 15 ./corpus.sh; cat logs/gates2.sum; ./gates3b.sh; echo AFTERDONE

cd $B/wp-5606-probes; K=$PWD/bin/mg/kiln++; W=$B/wp-5584-probes/c2g/kiln++; M=$B/bin/main-15068a2d8/kiln++
python3 ptab.py $M > logs/ptab-main.txt; python3 ptab.py $W > logs/ptab-w.txt; tail -1 logs/ptab-main.txt logs/ptab-w.txt
./irdiff.sh $K mg > logs/irdiff-mg.txt; echo "irdiff: same $(grep -o ':same' logs/irdiff-mg.txt | wc -l)"; grep -E "DIFF|:rc" logs/irdiff-mg.txt
for l in 22 19; do python3 irsweep.py $W $K logs/irs-wmg-$l.txt -fclang-compat=$l; grep -vE " stderr " logs/irs-wmg-$l.txt; python3 stderrcmp.py $W $K logs/irs-wmg-$l.txt -fclang-compat=$l; done
echo SWEEPSDONE

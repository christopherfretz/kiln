#!/bin/bash
# rerun.sh <kiln++> <label>: the tables, IR callees, diagnostics, carriage
cd $B/wp-5610-probes; K=$1; L=$2; I="-nostdinc++ -isystem $B/wp-5610-probes/inc"
for lv in 22 19; do for s in c++20 c++23; do
 ./run.sh ${L}_$lv $s $K -fclang-compat=$lv $I
 ROWS=rowsc.txt SFX=c SYN=1 ./run.sh ${L}_$lv $s $K -fclang-compat=$lv $I
 ROWS=rowsp.txt SFX=p ./run.sh ${L}_$lv $s $K -fclang-compat=$lv
 echo "== $lv $s: rows vs gcc: $(python3 cmp.py $s gcc,${L}_$lv | grep -c '^\*') differ; vs f2: $(python3 cmp.py $s f2_$lv,${L}_$lv | grep -c '^\*') / c $(python3 cmp.py $s f2_$lv,${L}_$lv c | grep -c '^\*') / p $(python3 cmp.py $s f2_$lv,${L}_$lv p | grep -c '^\*')"
 echo "   validity vs clang: $(python3 cmp.py $s cl$lv,${L}_$lv c | grep -c '^\*'); vs main: $(python3 cmp.py $s main$lv,${L}_$lv c | grep '^\*' | tr -s ' ' | tr '\n' ';')"
 python3 diag.py $s cl$lv ${L}_$lv rowsc.txt | tee out/diag.$L.$lv.$s | tail -1
 echo "   panics: $(grep -l 'panicked\|internal compiler error' out/${L}_$lv.$s/*.log | wc -l)"
done; done
for t in x86_64 aarch64; do for lv in 22 19; do echo "ir $t $lv: $(python3 ir.py $t-unknown-linux-gnu $K $lv | grep same)"; done; done
car/run.sh $K; echo rc=$?

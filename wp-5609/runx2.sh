cd $B/wp-5609-probes
X=$B/bin/x2-toggles/kiln++
python3 measure.py w1+w2+w4 data/x2.jsonl 1 8 XC=$X
for k in 2048 4096 6145; do KILN_X=$k python3 measure.py w1+w2+w4 data/x2.jsonl 1 8 X$k=$X; done
echo DONE

#!/bin/bash
# post6.sh <build name>: corpus key diff WP-5685 -> WP-5686 at 22 and 19
ulimit -v 8388608; P=$B/wp-5686-probes; O=$B/wp-5685-probes; mkdir -p $P/kd; cd $P
until [ -x $P/$1/kiln++ ]; do sleep 5; done
for l in 22 19; do nice -n 15 python3 $O/keydiff.py $O/h3/kiln++ $P/$1/kiln++ $l 6 $P/kd/$1-$l.jsonl > $P/kd/$1-$l.out 2>&1; python3 $B/wp-5645-probes/keysum.py $P/kd/$1-$l.jsonl 80 > $P/kd/$1-$l.sum; echo done $l; done
nice -n 15 python3 $P/tab6.py $P/$1/kiln++ > $P/tab6-$1.txt 2>&1; echo tab6 $?
for l in 22 19; do nice -n 15 python3 $O/rc.py $P/$1/kiln++ $l 6 $P/kd/rc-$1-$l.jsonl > $P/kd/rc-$1-$l.sum 2>&1; echo rc $l; done
sed "s#hc1/kiln++#h3/kiln++#" $O/ir.py > $P/ir.py
for l in 22 19; do nice -n 15 python3 $P/ir.py $P/$1/kiln++ $l 6 $P/kd/ir-$1-$l.jsonl > $P/kd/ir-$1-$l.sum 2>&1; echo ir $l; done

#!/bin/bash
# chg.sh <kiln++> <tag>: the change list. Baseline dumps are WP-5603's (same main binary, same main files).
cd $B/wp-5613-probes; N=$1; T=$2; B=$B/wp-5603-probes; O=chg-$T.txt
{ bash units.sh $N $T
echo "-- units, base vs new"; for f in units/*.$T.dump; do b=$B/units/$(basename ${f/.$T./.base.}); cmp -s $b $f && echo "same $(basename $f)" || { echo "DIFF $f"; python3 cmp.py $b $f; }; done
c() { d=$1; l=$2; python3 corpus.py $N $d-$T $l; echo "-- $d"; python3 cmp.py -v $(cut -f1 $d-$T/index.tsv | while read n; do [ -f $B/$d-base/$n.dump ] && echo $B/$d-base/$n.dump $d-$T/$n.dump; done)
 awk -F'\t' 'NR==FNR{a[$1]=$3;next} ($1 in a)&&a[$1]!=$3{print "EXIT",$2,a[$1],"->",$3}' $B/$d-base/index.tsv $d-$T/index.tsv
 while IFS=$'\t' read n f r; do [ -f $B/$d-base/$n.err ] && ! cmp -s $B/$d-base/$n.err $d-$T/$n.err && echo "err differs $f"; done < $d-$T/index.tsv; }
c c22 corpus.list; LV=19 c wr19 wr.list; TT=aarch64-unknown-linux-gnu c wrarm wr.list
echo ALLDONE; } > $O 2>&1

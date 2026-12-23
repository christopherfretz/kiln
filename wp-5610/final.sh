#!/bin/bash
# final.sh: when gates2.sh has built bin/g3, the program tables, the new tests and the whole conformance with it
P=$B/wp-5610-probes; cd $P; until grep -q '^release' out/gates2/summary 2>/dev/null; do sleep 3; done; sleep 2
grep -q '^release rc=0' out/gates2/summary || { echo "no g3"; exit 1; }
export LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64; K=$P/bin/g3/kiln++
./rerun.sh $K g3 > rerun-g3.log 2>&1; ./newtests.sh $K > newtests-g3.log 2>&1
mv out/conf2 out/conf2-g2; ./conf.sh $K > conf-g3.log 2>&1
./units.sh $B/bin/main-15068a2d8/kiln++ $K > units-g3-main.log 2>&1
bin/xtask extents --kiln $K > out/extents-g3.log 2>&1; echo FINALDONE

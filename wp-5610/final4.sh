#!/bin/bash
# final4.sh: all-headers units (main against the merge) and extents with bin/g4
P=$B/wp-5610-probes; cd $P; export LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64; K=$P/bin/g4/kiln++
./units.sh $B/bin/main-15068a2d8/kiln++ $K > units-g4-main.log 2>&1
bin/xtask4 extents --kiln $K > out/extents-g4.log 2>&1; echo "extents rc=$?" >> out/extents-g4.log; echo FINALDONE >> out/extents-g4.log

#!/bin/bash
# off.sh: units (keys dumps, all headers), then records-off IR+diagnostics, main against final; P=3, niced
cd $B/wp-5613-probes; echo $$ > r2/off.pid; ulimit -c 0
nice -n 15 bash units.sh $PWD/r2/final/kiln++ final > r2/units.log 2>&1
sed 's/-P 5/-P 3/; s/ulimit -v 12000000/ulimit -v 8388608/; s/timeout 120 \$k/timeout 120 nice -n 15 $k/' ircmp.sh > r2/ircmp3.sh
bash r2/ircmp3.sh $PWD/r2/final/kiln++ irlist r2/off.out > r2/off.sum 2>&1; echo DONE >> r2/off.sum

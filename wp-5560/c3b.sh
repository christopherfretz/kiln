#!/bin/bash
cd $B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 2; done
nice -n 15 python3 corpus3.py $PWD/bin/fin/kiln++ corpus/new3-0 0; nice -n 15 python3 corpus3.py $PWD/bin/fin/kiln++ corpus/new3-1 1; echo done

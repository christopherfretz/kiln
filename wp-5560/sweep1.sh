#!/bin/bash
# sweep1.sh <kiln> <outdir> <keys>
ulimit -v 8388608
cd $B/wp-5560-probes
nice -n 15 python3 corpus.py $1 corpus/$2 $3; echo "$2 rc=$?" >> corpus/log

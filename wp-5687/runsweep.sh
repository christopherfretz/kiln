#!/bin/bash
cd $B/wp-5687-probes
python3 sweep.py $PWD/bin1/kiln++ $B/wp-5604-probes/corpus.list sw22 3500 > sw22.log 2>&1
python3 sweep.py $PWD/bin1/kiln++ $B/wp-5604-probes/corpus19.list sw19 3500 > sw19.log 2>&1

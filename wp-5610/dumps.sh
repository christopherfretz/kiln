#!/bin/bash
# dumps.sh: the dump comparison over the whole corpus, main against the merge (bin/g4), then WP-5557's final binary if there is one of that commit
P=$B/wp-5610-probes; cd $P; until grep -q '^bins ready' out/gates4/summary; do sleep 3; done
python3 dumpall.py $B/bin/main-15068a2d8/kiln++ $P/bin/g4/kiln++ $P/out/dumps-main; echo "DUMPS rc=$?"

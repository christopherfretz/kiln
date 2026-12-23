#!/bin/bash
# builds every test binary of the gates once (cargo calls one after another), logs b-*.log
P=$B/wp-5619-probes; W=$B/worktrees/wp-5619; cd $W; L=$P/gates-final.log
source $LEAD/scripts/kiln-env.sh $W >/dev/null 2>&1
echo "$(date +%T) head $(git rev-parse HEAD) dirty=$(git status --short | wc -l)" >> $L
b() { n=$1; shift; rm -f $P/b-$n.log; $P/cl.sh b-$n.log "$@" >/dev/null 2>&1; echo "$(date +%T) build $n: $(tail -1 $P/b-$n.log)" >> $L; }
b driver test --no-run -p kiln_driver --lib --bins --test retired_vars --test error_node_reachability --test ns_requal --test written_refs_carry --test pch_snapshot --test written_ref_keys --test modules_bmi --test modules_image_using
b libs test --no-run -p kiln_ast -p kiln_sema -p kiln_oven --lib
b parse test --no-run -p kiln_parse
echo "$(date +%T) build done" >> $L

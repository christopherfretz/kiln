#!/bin/bash
# WT=<worktree> bis.sh <commit>...: build each commit in worktree $WT (one lock hold per build, yields to other waiters), measure the bisection units
export SP=$T/claude-0/-Volumes-AgentWork-the lead/bca2b627-42f3-4d36-8499-27c70fec877e/scratchpad
cd $B/wp-5609-probes; WT=${WT:-wp-5609-b1}
for c in "$@"; do
  h=$(git -C $B/worktrees/$WT rev-parse --short=10 $c)
  if [ ! -x $B/bin/bis-$h/kiln++ ]; then
    git -C $B/worktrees/$WT checkout -q --detach $h || exit 1
    urgent() { for p in $(pgrep -x flock); do readlink /proc/$p/cwd; done | grep -q 5557; }
    while urgent; do sleep 15; done
    bash build.sh $WT $B/bin/bis-$h > logs/bis-$h.log 2>&1 || { echo "FAIL $h"; continue; }
  fi
  python3 measure.py bis data/bis.jsonl 2 6 $h=$B/bin/bis-$h/kiln++
  echo "measured $h $(date +%T)"
done

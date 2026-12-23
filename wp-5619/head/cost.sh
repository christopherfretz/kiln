#!/bin/bash
# cost.sh <base release kiln++> <head release kiln++> : instructions:u (3 runs) and peak memory, -fsyntax-only, C++26, level 22
P=$B/wp-5619-probes; S=$B/worktrees/wp-5619/tests/stress/expansion-iterating-user-iterator.cpp
cd $B/wp-5557-probes/hdr
for u in "all-stdcxx.cpp:" "all-cxx.cpp:-stdlib=libc++" "$S:"; do f=${u%%:*}; x=${u#*:}
 for r in 1 2 3; do for b in base:$1 head:$2; do
  o=$(perf stat -x, -e instructions:u /usr/bin/time -f 'RSS %M' ${b#*:} -std=c++26 $x -fclang-compat=22 -fsyntax-only -w $f 2>&1); 
  echo "$(basename $f) ${b%%:*} $(echo "$o" | awk -F, '/instructions/{print $1}') $(echo "$o" | sed -n 's/^RSS //p') errors=$(echo "$o" | grep -c 'error:')"; done; done; done | tee $P/cost.log
python3 - $P/cost.log <<'Y'
import sys,statistics as st
d={}
for l in open(sys.argv[1]):
    f,b,n,r,e=l.split(); d.setdefault((f,b),[]).append((int(n),int(r)))
for f in dict.fromkeys(k[0] for k in d):
    m={b:[st.median(x[i] for x in d[f,b]) for i in (0,1)] for b in('base','head')}
    print(f,*(f"{n}: {m['base'][i]} -> {m['head'][i]} ({100*(m['head'][i]/m['base'][i]-1):+.3f}%)" for i,n in enumerate(('instructions','peak KiB'))))
Y

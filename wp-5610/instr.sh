#!/bin/bash
# instr.sh <base> <new>: instructions:u and max RSS (KB), all-headers units and the stress unit, -fsyntax-only, level 22, 5 runs alternating
S=$B/wp-5557-probes/hdr; cd $B/wp-5610-probes/hdr
for std in c++20 c++23; do for u in "$S/all-stdcxx.cpp:" "$S/all-cxx.cpp:-stdlib=libc++" "$S/stress.cpp:"; do f=${u%%:*}; x=${u#*:}
 for r in 1 2 3 4 5; do for b in base:$1 new:$2; do
  n=$(perf stat -x, -e instructions:u /usr/bin/time -f 'RSS,%M' ${b#*:} -std=$std $x -fclang-compat=22 -fsyntax-only -w $f 2>&1 | awk -F, '/instructions/{i=$1} /^RSS/{m=$2} END{print i, m}')
  echo "$std ${f##*/} ${b%%:*} $n"; done; done; done; done

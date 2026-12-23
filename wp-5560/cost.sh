#!/bin/bash
cd $B/wp-5560-probes/cost; ulimit -v 16777216
M=$B/bin/main-301d44dbb/kiln++; N=$B/wp-5560-probes/bin/rel/kiln++
for f in op ctl; do for r in off on keys; do for w in M N; do
 case $r in off) a=;; on) a=-fkiln-written-refs;; keys) a="-fkiln-written-refs -fkiln-written-ref-keys";; esac
 F="--target=x86_64-unknown-linux-gnu -fclang-compat=22 -std=c++26 -freflection -fsyntax-only $a $f.cpp"
 I=$(for i in 1 2 3; do perf stat -x, -e instructions:u ${!w} $F 2>&1 >/dev/null | grep instructions | cut -d, -f1; done | sort -n | tr '\n' ' ')
 ${!w} $F -fkiln-memory-report > mem 2>&1; rc=$?
 echo "$f $r $w rc=$rc instr=$I $(grep -E 'memory: (total|written_refs)' mem | tr '\n' ' ')"
done; done; done

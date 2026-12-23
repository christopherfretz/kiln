#!/bin/bash
# one run each: off / on / full option (summary off): instructions:u and peak
cd $B/wp-5604-probes
for f in shapes/tab*.cpp shapes/inst_ctor.cpp; do for o in off on opt; do case $o in off) E="KILN_STARTUP_SUMMARY=0"; A=;; on) E=$X; A=;; opt) E="KILN_STARTUP_SUMMARY=0"; A=-fkiln-static-init-facts;; esac; r=$( { env $E /usr/bin/time -f "%M" perf stat -x, -e instructions:u bin3/kiln++ -std=c++20 -w -fsyntax-only $A $f; } 2>&1 | grep -v "^$" | tail -2 | cut -d, -f1| tr '\n' ' '); echo "$(basename $f) $o $r"; done; done | awk '{if($2=="off"){i=$3;m=$4;printf "%s insn=%.0fM peak=%.1fMiB",$1,i/1e6,m/1024}else printf " | %s insn %+.1f%% peak %+.1f%%",$2,100*($3/i-1),100*($4/m-1); if($2=="opt")print ""}'

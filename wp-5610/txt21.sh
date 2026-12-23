#!/bin/bash
# txt21.sh: the 21 programs with main, the head's build and clang, no -W flags; out in txt21/
P=$B/wp-5610-probes; O=$P/txt21; cd $P/t; I="-nostdinc++ -isystem $P/inc"
for n in $(cat $P/d21.txt); do for s in c++20 c++23; do for l in 22 19; do
 for c in main head clang; do case $c in main) K="$B/bin/main-15068a2d8/kiln++ -fclang-compat=$l";; head) K="$P/bin/g3/kiln++ -fclang-compat=$l";; clang) K=clang++-$l;; esac
 h=""; [ $c = clang ] || h="$I"; $K -std=$s $h -c -o $O/x.o $n.cpp > $O/$n.$c.$l.$s.raw 2>&1; echo $? > $O/$n.$c.$l.$s.rc
 grep -aE '(error|warning|note): ' $O/$n.$c.$l.$s.raw | sed -E 's/^\S*\/(compare[^:]*)/\1/' > $O/$n.$c.$l.$s.txt; done; done; done; done; rm -f $O/x.o

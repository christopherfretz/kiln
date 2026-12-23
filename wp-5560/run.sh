#!/bin/bash
# usage: run.sh file.cpp ... : source, kiln rows, kiln rc, gcc rc
K=${K:-$B/bin/main-301d44dbb/kiln++}
G=$B/gcc16/usr/local/bin/g++
export LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
for f in "$@"; do
 echo "=== $f"; cat -n $f
 $K -std=c++26 -freflection -fsyntax-only -fkiln-dump-written-refs $f > $T/wr.$$ 2>$T/we.$$; rc=$?
 echo "--- kiln rc=$rc"; cat $T/wr.$$; grep -E "error|warning" $T/we.$$
 $G -std=c++26 -freflection -fsyntax-only $f > $T/ge.$$ 2>&1; rc=$?
 echo "--- gcc16 rc=$rc"; grep -E "error" $T/ge.$$
done
rm -f $T/wr.$$ $T/we.$$ $T/ge.$$

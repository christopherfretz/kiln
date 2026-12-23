#!/bin/bash
# one file: dump with and without the mutant
P=$B/wp-5560-probes; f=$1; cd $B/worktrees/wp-5560; ulimit -v 8388608
std=$(grep -m1 "^//@ std:" $f | sed 's/.*std: *//' | awk '{print $1}'); a=$(grep "^//@ args:" $f | sed 's/.*args://' | tr '\n' ' ')
r(){ KILN_MUT=$1 timeout 100 $B/target-wp-5560-mut/debug/kiln++ -std=${std:-c++26} -freflection $a -fsyntax-only -fkiln-dump-written-refs $f 2>&1; echo "rc=$?"; }
x=$(r ""); y=$(r $2); [ "$x" = "$y" ] && echo "same $f $(tail -n1 <<<"$x")" || echo "DIFF $f"

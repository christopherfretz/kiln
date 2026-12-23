#!/bin/bash
# units.sh <base kiln++> <new kiln++>: diagnostics of the all-headers units and of users.cpp (exit code too), base against new
P=$B/wp-5610-probes; d=$P/out/units; mkdir -p $d; export P d
u(){ IFS='|' read u std lvl lib x <<<"$1"; n=$u.$std.$lvl.$lib; r=""; for s in base:$B new:$N; do t=${s%%:*} k=${s#*:}; o="-fsyntax-only"; [ $u = users ] && o="-o $d/$n.$t.exe"
 timeout 900 $k -std=$std $x -fclang-compat=$lvl -Wall -Wextra -Wsystem-headers -ferror-limit=0 $o $P/hdr/$u.cpp > $d/$n.$t.txt 2>&1; r="$r $t rc=$?"; [ -f $d/$n.$t.exe ] && { $d/$n.$t.exe; r="$r run=$?"; rm -f $d/$n.$t.exe; }; done
 for t in base new; do sed -i 's#$B/worktrees/[^/]*/#ROOT/#g' $d/$n.$t.txt; done
 cmp -s $d/$n.base.txt $d/$n.new.txt && c=identical || c=DIFFERENT; echo "$n $c$r, $(wc -l < $d/$n.new.txt) lines, $(grep -c 'error:' $d/$n.new.txt) errors, $(grep -c 'warning:' $d/$n.new.txt) warnings"; }
export -f u; export B=$1 N=$2
for std in c++20 c++23; do for l in 22 19; do for u in all-stdcxx users; do echo "$u|$std|$l|libstdcxx14|"; done; for u in all-cxx users; do echo "$u|$std|$l|libcxx22|-stdlib=libc++"; echo "$u|$std|$l|libcxx19|-nostdinc++ -isystem/usr/lib/llvm-19/include/c++/v1 -stdlib=libc++"; done; done; done | xargs -P 3 -d '\n' -I{} bash -c 'u "{}"' | sort
echo done

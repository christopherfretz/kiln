#!/bin/bash
# IR and stderr of WP-5584 and of main vs mine: all-headers units and Support files, both levels
ulimit -v 8388608; cd $B/wp-5606-probes; mkdir -p late/hs
one(){ rc=; tag=$1; lv=$2; shift 2; O=$B/wp-5606-probes/late/hs/$tag@$lv
for s in m:$B/bin/main-15068a2d8/kiln++ w:$B/wp-5584-probes/c2n/kiln++ f:$B/wp-5606-probes/bin/f/kiln++; do
 nice -n 15 timeout 300 ${s#*:} --target=x86_64-unknown-linux-gnu -w -O0 -S -emit-llvm -fclang-compat=$lv "$@" -o - 2>$O.${s%%:*}.err | grep -v '^!llvm.ident\|kiln' > $O.${s%%:*}.ll; rc="$rc/${PIPESTATUS[0]}"; done
r="$tag@$lv rc=$rc lines=$(wc -l < $O.f.ll)"; for s in w m; do cmp -s $O.$s.ll $O.f.ll && r="$r $s:ir=same" || r="$r $s:ir=DIFFER"; cmp -s $O.$s.err $O.f.err && r="$r err=same" || r="$r err=DIFFER"; done; echo "$r"
case "$r" in *DIFFER*) ;; *) rm -f $O.m.ll $O.w.ll $O.f.ll $O.m.err $O.w.err $O.f.err;; esac; }
export -f one; S=$B/wp-5584-probes/src
{ for l in 22 19; do for s in 17 20 23; do echo "gnu$s $l -std=c++$s $B/wp-5584-probes/units/gnu_all.cpp"; echo "lcx$s $l -std=c++$s -stdlib=libc++ $B/wp-5584-probes/units/lcx_all.cpp"; done
  while read f; do echo "sup-$(basename $f .cpp) $l -std=c++17 -I$S/cfg -I/usr/lib/llvm-19/include -I$S/llvm/llvm/lib/Support $S/$f"; done < $B/wp-5584-probes/support-ok.txt; done; } | xargs -P 4 -L 1 bash -c 'one "$@"' _ > logs/hdrsup2.txt
echo "units $(wc -l < logs/hdrsup2.txt)"; sed -E 's/^\S+ (rc=\S+) lines=[0-9]+ /\1 /' logs/hdrsup2.txt | sort | uniq -c; grep "lines=0 " logs/hdrsup2.txt | wc -l; echo HSDONE

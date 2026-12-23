#!/bin/bash
# supir.sh <file> <level>: IR and stderr of main vs this side for one LLVM Support file
f=$1; lv=$2; S=$B/wp-5584-probes/src; n=$(basename $f .cpp)@$lv; O=$B/wp-5606-probes/late/sup
F="--target=x86_64-unknown-linux-gnu -w -O0 -S -emit-llvm -fclang-compat=$lv -std=c++17 -I$S/cfg -I/usr/lib/llvm-19/include -I$S/llvm/llvm/lib/Support"
$B/bin/main-15068a2d8/kiln++ $F -o $O/$n.a.ll $S/$f 2>$O/$n.a.err; a=$?
$B/wp-5606-probes/bin/m/kiln++ $F -o $O/$n.b.ll $S/$f 2>$O/$n.b.err; b=$?
i=DIFFER; cmp -s <(grep -v '^!llvm.ident\|kiln' $O/$n.a.ll) <(grep -v '^!llvm.ident\|kiln' $O/$n.b.ll) && i=same
e=DIFFER; cmp -s $O/$n.a.err $O/$n.b.err && e=same
echo "$n rc=$a/$b ir=$i stderr=$e lines=$(wc -l < $O/$n.b.ll)"

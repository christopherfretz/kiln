#!/bin/bash
# ircmp.sh <kiln++> : IR and diagnostics of every expansion-statement test for KILN_X5619 = "" vs a, c, t, at both levels.
K=$1; TT=${2:-x86_64-unknown-linux-gnu}; W=$B/worktrees/wp-5619; O=$B/wp-5619-probes/ir-$TT; mkdir -p $O; T=--target=$TT
files=$(grep -rl 'template for' $W/tests/conformance $W/tests/codegen $W/tests/stress --include=*.cpp | sort)
echo "files: $(echo "$files" | wc -l)"
for x in a c t; do for lv in 22 19; do for o in O0 O2; do n=0; d=0; e=0; list=
 for f in $files; do
  a="$(sed -n 's,^//@ args: ,,p' $f | tr '\n' ' ')"; std=$(sed -n 's,^//@ std: ,,p' $f | awk '{print $1; exit}'); [ -z "$std" ] && std=c++26
  cd $(dirname $f); b=$(echo $f | sed "s,$W/tests/,,; s,/,_,g")
  for v in "" $x; do KILN_X5619=$v timeout 120 $K -std=$std $T $a -fclang-compat=$lv -$o -S -emit-llvm -o $O/$b.${v:-m}.ll $f >$O/$b.${v:-m}.diag 2>&1; echo "rc=$?" >> $O/$b.${v:-m}.diag; done
  n=$((n+1)); cmp -s $O/$b.m.diag $O/$b.$x.diag || { e=$((e+1)); list="$list DIAG:$b"; }
  if [ -s $O/$b.m.ll ] || [ -s $O/$b.$x.ll ]; then cmp -s $O/$b.m.ll $O/$b.$x.ll || { d=$((d+1)); list="$list IR:$b"; }; fi
 done; echo "form=$x level=$lv -$o files=$n ir-with-output=$(ls $O | grep -c '\.m\.ll$') ir-differs=$d diag-differs=$e"; for l in $list; do echo "    $l"; done
 find $O -mindepth 1 -delete
done; done; done

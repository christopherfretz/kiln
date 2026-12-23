#!/bin/bash
# count.sh <outdir>: runs the instrumented kiln on every unit; one log per unit/level/std
ulimit -v 8388608; export K=${KILN:-$B/target-wp-5606/harness/kiln++} O=$1; mkdir -p $O; [ -e $K ] || ln -s kiln $K
. $B/wp-5606-probes/units/flags.sh
export T="--target=x86_64-unknown-linux-gnu -w -O0 -S -emit-llvm -o /dev/null"
S=$B/wp-5584-probes/src; U84=$B/wp-5584-probes/units
run(){ n=$1; shift; KILN_WP5606=${MODE:-ceb} nice -n 15 timeout 300 $K $T "$@" > $O/$n.log 2>&1; r=$?; echo "$n rc=$r moved=$(grep -c MOVED $O/$n.log)"; }
export -f run
{ for lv in 22 19; do
 for s in 17 20 23; do for u in gnu_all gnu_dir lcx_all; do x=; [ $u = lcx_all ] && x=-stdlib=libc++
   echo "run $u.c++$s@$lv $x -std=c++$s -fclang-compat=$lv $U84/$u.cpp"; done
   echo "run allstd-gnu.c++$s@$lv -std=c++$s -fclang-compat=$lv units/allstd.cpp"
   echo "run allstd-lcx.c++$s@$lv -stdlib=libc++ -std=c++$s -fclang-compat=$lv units/allstd.cpp"; done
 for f in $(cat $B/wp-5584-probes/support-ok.txt); do echo "run sup-$(basename $f .cpp)@$lv -fclang-compat=$lv -std=c++17 -I$S/cfg -I/usr/lib/llvm-19/include -I$S/llvm/llvm/lib/Support $S/$f"; done
done; } > $O.cmds
cd $B/wp-5606-probes; xargs -d '\n' -P 4 -I{} bash -c '{}' < $O.cmds > $O.summary

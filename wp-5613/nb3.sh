# nb.sh <kiln++> <outdir>: every nb program x level x mode
K=$1; O=$2; mkdir -p $O
one() { f=$1; K=$2; O=$3; b=$(basename $f .cpp); std=${b#*.}; X=; [ $std = c++26 ] && X=-freflection
 for L in 22 19; do for M in off dump both; do
 case $M in off) A=;; dump) A=-fkiln-dump-written-refs;; both) A="-fkiln-written-ref-keys -fkiln-dump-written-refs";; esac
 ( ulimit -v 12000000; timeout 120 $K --target=x86_64-unknown-linux-gnu -std=$std $X -fsyntax-only -fclang-compat=$L $A $f >$O/$b.$L.$M.out 2>$O/$b.$L.$M.err ) 2>/dev/null; echo "$b L$L $M rc=$? $(grep -aoE 'internal check failed.*|overflowed its stack|panicked.*' $O/$b.$L.$M.err | sort | uniq -c | head -4 | tr '\n' '~' | cut -c1-260)"; done; done; }
export -f one
ls $B/wp-5613-probes/nb3/*.cpp | xargs -P 6 -I{} bash -c 'one {} '$K' '$O | sort > $O.txt
grep -c . $O.txt

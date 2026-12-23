# r.sh <kiln++> <file> <std> : exit and first/last err lines for records off / keys / dump / both at 22 and 19
K=$1; F=$2; STD=${3:-c++20}
for L in 22 19; do for M in off keys dump both; do
 case $M in off) A=;; keys) A=-fkiln-written-ref-keys;; dump) A=-fkiln-dump-written-refs;; both) A="-fkiln-written-ref-keys -fkiln-dump-written-refs";; esac
 ( ulimit -v 8000000; timeout 60 $K --target=x86_64-unknown-linux-gnu -std=$STD $X -fsyntax-only -fclang-compat=$L $A $F >$T/o.$$ 2>$T/e.$$ ); rc=$?
 echo "$(basename $F) L$L $M rc=$rc | $(grep -aE 'error|panick|overflow|internal|assert|lies|partial [0-9]+ has' $T/e.$$ | head -3 | cut -c1-300 | tr '\n' '~')"
done; done; rm -f $T/o.$$ $T/e.$$

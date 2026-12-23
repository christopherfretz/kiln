# r2.sh <kiln++> <outdir> <files...>: each program, levels 22/19, modes off/keys/dump/both
K=$1; O=$2; shift 2; mkdir -p $O
export K O
one(){ f=$1; b=$(basename $f .cpp); std=${b##*.}; X=; [ $std = c++26 ] && X=-freflection
 for L in 22 19; do for M in off keys dump both; do case $M in off) A=;; keys) A=-fkiln-written-ref-keys;; dump) A=-fkiln-dump-written-refs;; both) A="-fkiln-written-ref-keys -fkiln-dump-written-refs";; esac
 ( ulimit -c 0; ulimit -v 12000000; timeout 120 $K --target=x86_64-unknown-linux-gnu -std=$std $X -fsyntax-only -fclang-compat=$L $A $f >$O/$b.$L.$M.out 2>$O/$b.$L.$M.err ) 2>/dev/null; echo "$b L$L $M rc=$? $(grep -aoE 'internal check failed.*|overflowed its stack|panicked.*|error:.*' $O/$b.$L.$M.err | sort | uniq -c | head -3 | tr '\n' '~' | tr -s ' ' | cut -c1-${W:-230})"; done; done; }
export -f one
printf '%s\n' "$@" | xargs -P 6 -I{} bash -c 'one {}' | sort

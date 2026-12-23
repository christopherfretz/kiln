#!/bin/bash
# run.sh <kiln++> <out.tsv> [std]: exit code, or E:<first error>, of every program at each compiler
export K=$1; OUT=$2; export STD=${3:-c++20}; cd $B/wp-5606-probes; export W0=$(mktemp -d $T/wp5606.XXXX)
export T=--target=x86_64-unknown-linux-gnu
one(){ local src=$1; shift; if "$@" -std=$STD -O0 -w $src -o $W/a.out 2>$W/err; then timeout 10 $W/a.out; echo -n "$?"; else echo -n "E:$(grep -m1 -oE '(error|fatal error|panicked).*' $W/err | cut -c8-75)"; fi; }
row(){ n=$1; s=p/$n.cpp; W=$W0/$n; mkdir $W
 printf '%s\t%s\t%s\t%s\t%s\t%s\n' $n "$(one $s clang++-22 $T)" "$(one $s clang++-19 $T)" "$(one $s g++)" "$(one $s $K $T -fclang-compat=22)" "$(one $s $K $T -fclang-compat=19)" > $W/row; }
export -f one row
xargs -P 12 -I{} bash -c 'row {}' < order.txt
{ printf 'program\tclang22\tclang19\tg++14\tkiln@22\tkiln@19\n'; for n in $(cat order.txt); do cat $W0/$n/row; done; } > $OUT
find "$W0" -delete

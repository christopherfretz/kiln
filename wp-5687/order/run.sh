#!/bin/bash
cd $B/wp-5687-probes/order; K=$B/bin/main-301d44dbb/kiln++
export LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
for f in before after before_noz after_noz; do for std in 17 20 23; do
 line="$f c++$std:"
 for c in "kiln22 $K -fclang-compat=22" "kiln19 $K -fclang-compat=19" "clang22 clang++-22" "clang19 clang++-19" "g++14 g++" "g++16 $B/gcc16/usr/local/bin/g++"; do
  set -- $c; n=$1; shift
  if $@ -std=c++$std $f.cpp -o x.$f.$std.$n 2>x.err; then ./x.$f.$std.$n; r=$?; else r="ERR($(head -1 x.err))"; fi
  line="$line $n=$r"
 done; echo "$line"; done; done

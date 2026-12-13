#!/bin/bash
# Re-runs every counterexample: ./all.sh > evidence.txt
cd "$(dirname "$0")"
t() { echo "=========== $*"; ./run.sh "$@"; }
t c1.cpp -DALT --
t c2.cpp -isystem sysP -- -isystem sysP -DALT
t c3.cpp -DALT --
t c4.cpp -- -DALT
t c4b.cpp -- -DALT
t c5.cpp -- -DALT
t c6.cpp -- -DALT
t c7.cpp -- '-DLIB_NS_BEGIN=namespace lib { inline namespace v2 {' '-DLIB_NS_END=} }'
t c8.cpp -isystem sysA -- -isystem sysB -DALT
t r1_if_tag.cpp -- '-DTAG(x)=TAG(x); } namespace shifted { void z()'
t r2_named_variadic.cpp -DALT --
for cc in clang++-19 clang++-22 g++; do echo "-- $cc: mention between a function-like name and ("; $cc -std=c++26 -E -P -w r4_factf_mention.cpp | grep -v "^$"; done
for cc in clang++-19 clang++-22 g++; do echo "-- $cc: __VA_OPT__ in a non-variadic macro"; $cc -std=c++26 -E -P -w r3_vaopt_nonvariadic.cpp | grep -v '^$'; done
for fl in "" "-DALT"; do for f in c4.cpp c4b.cpp c6.cpp; do echo "linkage $f [$fl]: $(clang++-22 -std=c++26 -S -emit-llvm -o - $fl $f | grep '^declare' | sed 's/declare [a-z0-9]* //;s/ #.*//' | tr '\n' ' ')"; done; done

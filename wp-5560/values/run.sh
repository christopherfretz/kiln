#!/bin/bash
# usage: run.sh file.cpp  -> .refs .ast .ll .gcc
K=$B/bin/main-301d44dbb/kiln++; f=$1; b=${f%.cpp}; shift
C="--gcc-toolchain=$B/gcc16/usr/local -std=c++26 -freflection --target=x86_64-unknown-linux-gnu $*"
$K $C -fsyntax-only -fkiln-dump-written-refs -fkiln-written-ref-keys $f > $b.refs 2> $b.err; echo "kiln refs $?"
$K $C -fsyntax-only -fdump-ast=ids $f > $b.ast 2>> $b.err; echo "kiln ast $?"
$K $C -S -emit-llvm -o $b.ll $f 2>> $b.err; echo "kiln ll $?"
LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64 $B/gcc16/usr/local/bin/g++ -std=c++26 -freflection -S -o $b.s $f > $b.gcc 2>&1; echo "gcc $?"

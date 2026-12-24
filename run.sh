#!/bin/sh
# run.sh COMPILER [level]: writes the module file in one process, imports it in another; prints the constants read
K=$1; F="-std=c++20 -w --target=x86_64-unknown-linux-gnu"; case $K in *kiln*) F="$F -fclang-compat=${2:-22}";; esac
T=$(mktemp -d); $K $F --precompile m.cppm -o "$T/m.pcm" || exit 1
for u in after before; do printf '%-7s' $u; $K $F -S -emit-llvm -o - -fmodule-file=m="$T/m.pcm" $u.cpp | sed -nE 's/^@u_(class|array|scalar) = .*global i32 ([0-9]+).*/\1 \2/p' | tr '\n' ' '; echo; done; rm -r "$T"

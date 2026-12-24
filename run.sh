#!/bin/sh
# run.sh COMPILER [level]: the constants read by an importer, a precompiled header's user and the text. 3 is right everywhere.
K=$1; T=$(mktemp -d); F="-std=c++20 -w --target=x86_64-unknown-linux-gnu"
case $K in *kiln*) F="$F -fclang-compat=${2:-22}"; IMAGE="-fkiln-bmi-kind=2 -fkiln-bmi-image";; esac
show() { sed -nE 's/^@u_(class|array|scalar) = .*global i32 ([0-9]+).*/\1 \2/p' | tr '\n' ' '; echo; }
printf 'text           '; $K $F -S -emit-llvm -o - text.cpp | show
$K $F -x c++-header h.h -o "$T/h.pch"; printf 'PCH            '; $K $F -S -emit-llvm -o - -include-pch "$T/h.pch" pch.cpp | show
$K $F --precompile m.cppm -o "$T/m.pcm"
for u in after before; do printf 'module %-7s ' $u; $K $F -S -emit-llvm -o - -fmodule-file=m="$T/m.pcm" $u.cpp | show; done
[ -n "$IMAGE" ] && $K $F $IMAGE --precompile m.cppm -o "$T/i.pcm" && for u in after before; do printf 'image  %-7s ' $u; $K $F $IMAGE -S -emit-llvm -o - -fmodule-file=m="$T/i.pcm" $u.cpp | show; done
rm -r "$T"

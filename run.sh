#!/usr/bin/env bash
# run.sh <reader kiln++> <writer kiln++>: which inline variable of m the importer starts, by who wrote the module file.
# Reads the emitted IR only. Both compilers are started as the same path, so that only the bytes of the file differ.
set -u
[ $# -eq 2 ] || { echo "usage: run.sh <reader kiln++> <writer kiln++>"; exit 2; }
S=$(cd "$(dirname "$0")" && pwd); R=$(realpath "$1"); W=$(realpath "$2")
T=$(mktemp -d); cp "$S/m.cppm" "$S/use.cpp" "$T"; cd "$T"; mkdir bin
as() { cp -f "$1" bin/new && mv -f bin/new bin/kiln++; shift; ./bin/kiln++ "$@"; }
answer() { # <ir>: array bound = value of read; the variables named in @llvm.global_ctors
  b=$(grep -oE '^@b = .*\[[0-9]+ x' "$1" | grep -oE '[0-9]+ x' | cut -d' ' -f1)
  s=$(grep '^@llvm.global_ctors' "$1" | grep -oE 'ptr @[uw] ' | cut -d@ -f2 | tr -d ' \n')
  echo "read=$b starts=${s:-none} | $(grep -E '^@[uw] = ' "$1" | sed -E 's/ = .*i32 /=/; s/,.*//' | sort | tr '\n' ' ')"
}
for level in 22 19; do
  for form in "" "-fkiln-bmi-image" "-fkiln-bmi-kind=2 -fkiln-bmi-image"; do
    for who in own old; do
      [ $who = own ] && C=$R || C=$W
      F="-std=c++23 -w -fclang-compat=$level"
      rm -f m.pcm u.ll
      as "$C" $F $form --precompile m.cppm -o m.pcm || { echo "$level [$form] $who: file not written"; continue; }
      as "$R" -v $F $form -fmodule-file=m=m.pcm -S -emit-llvm use.cpp -o u.ll > log 2>&1; rc=$?
      note=$(grep -E "^(note|warning|error|fatal error): |: (error|fatal error): " log | tr '\n' ';')
      if [ $rc -eq 0 ]; then a=$(answer u.ll); else a="NOT COMPILED"; fi
      echo "$level [${form:-module file}] $who: exit=$rc $a| ${note:-no note}"
    done
  done
done

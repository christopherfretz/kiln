#!/bin/bash
# run.sh <kiln++> <level: 22|19> [program directory ...]
# One line per program, optimization level and role. Right: "5 5", for 01 "exe 55 lib 55".
K=$1; L=$2; shift 2
H=$(cd "$(dirname "$0")" && pwd); [ $# = 0 ] && set -- "$H"/programs/*/
W=$(mktemp -d) || exit 2
trap 'find "$W" -mindepth 1 -delete; rmdir "$W"' EXIT
C=clang++-$L
cc() { # cc <kiln|clang> <options and files>
  local who=$1; shift
  if [ "$who" = kiln ]; then "$K" -fclang-compat="$L" "$@"; else "$C" "$@"; fi
}
for d in "$@"; do
  n=$(basename "$d")
  for o in -O0 -O2; do for r in "kiln clang" "clang kiln"; do
    set -- $r; find "$W" -mindepth 1 -delete
    if [ -f "$d/lib.cpp" ]; then # 01: main.cpp is the executable's unit, without -fPIC
      cc $2 -std=c++20 -w $o -fPIC -c "$d/lib.cpp" -o "$W/lib.o" &&
      $C -shared "$W/lib.o" -o "$W/libt.so" &&
      cc $1 -std=c++20 -w $o -c "$d/main.cpp" -o "$W/main.o" &&
      $C "$W/main.o" "$W/libt.so" -Wl,-rpath,"$W" -o "$W/x"
    else
      $C -c "$d/main.cpp" -o "$W/main.o" &&
      cc $1 -std=c++20 -w $o -fPIC -c "$d/one.cpp" -o "$W/one.o" &&
      cc $2 -std=c++20 -w $o -fPIC -c "$d/two.cpp" -o "$W/two.o" &&
      $C -shared "$W/two.o" -o "$W/libt.so" &&
      $C "$W/main.o" "$W/one.o" "$W/libt.so" -Wl,-rpath,"$W" -o "$W/x"
    fi || { echo "$n $L $o exe=$1 lib=$2: BUILD FAILED"; continue; }
    out=$("$W/x" 2>/dev/null); rc=$?
    [ $rc = 139 ] && out=SIGSEGV
    echo "$n $L $o exe=$1 lib=$2: $out rc=$rc"
  done; done
done 2>/dev/null

#!/bin/bash
# CXX="<compiler>" ./run.sh [N...]: an importer with N functions `g`; the module makes 50 instantiations that call `g`.
# Instructions (perf) or user time of the importer's compile.
. "$(dirname "$0")/../lib.sh"; w=$(mktemp -d); cd "$w" || exit 1
{ echo 'export module m;'; echo 'export template <class T> int call(T &t) { return g(t); }'
  for i in $(seq 50); do echo "export struct E$i {}; inline int g(E$i &) { return 1; }"; done
  echo 'export int in();'; echo 'int in() { int s = 0;'
  for i in $(seq 50); do echo "{ E$i e; s += call(e); }"; done; echo 'return s; }'; } > m.cppm
$CXX -std=c++20 --precompile m.cppm -o m.pcm; r=
for n in ${@:-200 400 800 1600}; do
  { echo 'import m;'; for i in $(seq $n); do echo "struct F$i {}; int g(F$i &);"; done; echo 'int main() { return in(); }'; } > i.cpp
  if command -v perf > /dev/null && perf stat -x, -e instructions:u -o p $CXX -std=c++20 -fsyntax-only -fmodule-file=m=m.pcm i.cpp
  then r="$r N=$n $(awk -F, '/instr/ {printf "%.2fG", $1/1e9}' p)"
  else TIMEFORMAT=%U; r="$r N=$n $( { time $CXX -std=c++20 -fsyntax-only -fmodule-file=m=m.pcm i.cpp; } 2>&1 )s"; fi
done
rm -f -- m.cppm m.pcm i.cpp p; cd /; rmdir "$w"; printf '%-34s %s\n' F17/a-many-functions "$r"

#!/bin/bash
# run.sh <kiln++> [<g++ 16>]: the value of `after` in each program (11 = the constraint holds, 10 = it does not).
# clang 22 leaves the constrained candidate out before its constraint is checked, so the check below, after the
# late `operator==`, is the first one. kiln at level 22 has made it earlier and keeps the answer.
cd "$(dirname "$0")" || exit 1
K=${1:?usage: run.sh <kiln++> [<g++ 16>]}; G16=${2:-g++-16}
val() { "$@" -std=c++20 -w -S -O0 -o - "$f" 2>/dev/null | grep -A3 '^"\?after"\?:' | grep -m1 '\.long' | grep -o '\b1[01]\b' | head -1; }
for f in early-check-*.cpp; do
  echo "$f kiln22=$(val "$K" -fclang-compat=22) clang22=$(val clang++-22) kiln19=$(val "$K" -fclang-compat=19) clang19=$(val clang++-19) g++14=$(val g++-14) g++16=$(val "$G16")"
done

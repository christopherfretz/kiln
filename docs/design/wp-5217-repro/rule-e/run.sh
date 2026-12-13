#!/bin/bash
# usage: run.sh <dir> <flagsC> <flagsC'> ; prints -E -P output and -fsyntax-only status for clang 19 and 22
d=$1; shift
cd "$(dirname "$0")/$d" || exit 1
for cfg in "$1" "$2"; do
  for cc in clang++-19 clang++-22; do
    out=$($cc -std=c++26 -I. -I../common $cfg -E -P unit.cpp 2>/dev/null | tr -s '\n ' ' ')
    $cc -std=c++26 -I. -I../common $cfg -fsyntax-only -w unit.cpp >/dev/null 2>err.txt; rc=$?
    echo "[$d] $cc [$cfg] rc=$rc :: $out"
    [ $rc -ne 0 ] && head -3 err.txt
    rm -f err.txt
  done
done

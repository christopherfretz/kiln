#!/usr/bin/env bash
# usage: run.sh <compiler> [flags...]; prints k at start-up and in main per program
for f in constant value constinit constant_noread usesys useusr; do
  rm -f a.out
  if "$@" -std=c++20 -O0 $f.cpp -o a.out 2>err.txt; then r=$(./a.out); else r="rejected: $(grep -m1 error err.txt)"; fi
  echo "$f: $r"
done

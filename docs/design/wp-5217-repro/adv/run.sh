#!/bin/bash
# usage: run.sh file.cpp [flagsC] -- [flagsC']
f=$1; shift
c=(); cp=(); cur=c
for a in "$@"; do if [ "$a" = "--" ]; then cur=cp; elif [ $cur = c ]; then c+=("$a"); else cp+=("$a"); fi; done
for cc in clang++-19 clang++-22 g++; do
  for cfg in C "C'"; do
    if [ "$cfg" = C ]; then fl=("${c[@]}"); else fl=("${cp[@]}"); fi
    if $cc -std=c++26 -fsyntax-only -w "${fl[@]}" $f 2>err.txt; then r=ok; else r="FAIL: $(head -2 err.txt | tr '\n' ' ')"; fi
    echo "$cc $cfg [${fl[*]}]: $r"
  done
done
for cfg in C "C'"; do
  if [ "$cfg" = C ]; then fl=("${c[@]}"); else fl=("${cp[@]}"); fi
  echo "--- -E $cfg (clang++-22 ${fl[*]})"; clang++-22 -std=c++26 -E -P -w "${fl[@]}" $f | grep -v '^$' | tr '\n' ' '; echo
  echo "--- -E $cfg (g++ ${fl[*]})"; g++ -std=c++26 -E -P -w "${fl[@]}" $f | grep -v '^$' | tr '\n' ' '; echo
done

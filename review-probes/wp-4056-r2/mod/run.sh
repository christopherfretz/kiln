#!/bin/bash
# run.sh <compiler> <tag>
C=$1; T=$2; set -e
$C -std=c++20 --precompile m.cppm -o m.$T.pcm
$C -std=c++20 -c m.$T.pcm -o m.$T.o
for f in u1 u2 u3 main; do $C -std=c++20 -fmodule-file=m=m.$T.pcm -c $f.cpp -o $f.$T.o; done
clang++-19 m.$T.o u1.$T.o u2.$T.o u3.$T.o main.$T.o -o t.$T && ./t.$T

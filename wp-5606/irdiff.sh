#!/bin/bash
# irdiff.sh <kiln++> <tag> [flags]: per program, does the module's IR (functions + globals, order kept, metadata/attrs dropped) equal clang 22's?
K=$1; tag=$2; shift 2; cd $B/wp-5606-probes; T=--target=x86_64-unknown-linux-gnu
norm(){ grep -E '^(@|define|  |[0-9]+:|\})' $1 | grep -v '^!' | sed -E 's/ #[0-9]+//g; s/, !.*$//; s/; preds.*//; s/ +$//'; }
for n in $(cat order.txt); do
 for lv in 22 19; do
 clang++-$lv $T -std=c++20 -O0 -w -S -emit-llvm p/$n.cpp -o ir/$n.clang$lv.ll 2>/dev/null; c=$?
 $K $T -fclang-compat=$lv "$@" -std=c++20 -O0 -w -S -emit-llvm p/$n.cpp -o ir/$n.$tag$lv.ll 2>/dev/null; k=$?
 if [ $c != 0 ] || [ $k != 0 ]; then echo -n "$n@$lv:rc$c/$k  "; else
 d=$(diff <(norm ir/$n.clang$lv.ll) <(norm ir/$n.$tag$lv.ll) | grep -c '^[<>]'); echo -n "$n@$lv:$( [ $d = 0 ] && echo same || echo DIFF$d)  "; fi; done; echo; done

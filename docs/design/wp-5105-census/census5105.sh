#!/bin/bash
# usage: census5105.sh <kiln++> <tag> <input.cpp> [env assignments...]
# writes <tag>.keys (sorted "key unaccounted" lines), <tag>.time (elapsed, user, maxrss KB), prints the per-kind table
K=$1; TAG=$2; IN=$3; shift 3
env "$@" KILN_5105_STATS=1 /usr/bin/time -f '%e %U %M' -o "$TAG.time" \
  "$K" -std=c++20 -fsyntax-only -fclang-compat=${COMPAT:-22} -fkiln-written-ref-keys -fkiln-dump-written-refs "$IN" 2>"$TAG.err" \
  | grep -E '^keys  key=.* rows=[0-9]+ unaccounted=' | sed -E 's/^keys  key=//; s/ rows=[0-9]+ unaccounted=/\t/' | sort > "$TAG.keys"
python3 - "$TAG" <<'PY'
import sys,collections
tag=sys.argv[1]
tot=collections.Counter(); cert=collections.Counter()
for l in open(tag+'.keys'):
    k,a=l.rstrip('\n').rsplit('\t',1)
    kind=k.split(':',1)[0]
    tot[kind]+=1; cert[kind]+= (a=='0')
print(tag, 'time(e,u,rssKB)=', open(tag+'.time').read().strip())
for kind in sorted(tot): print(f'  {kind:16} {tot[kind]:6} {cert[kind]:6}')
print(f'  {"total":16} {sum(tot.values()):6} {sum(cert.values()):6}')
PY
grep '5105-stats' "$TAG.err"; grep -c 'error' "$TAG.err"

#!/bin/bash
# lead-attack.sh <kiln++>: my attack programs; compares with the output of binF (previous accepted build) and prints only what matters
cd $B/wp-5613-probes/r2; N=$1; O=binF/kiln++; D=$(mktemp -d); bad=0; n=0
F="-std=c++20 -w -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs -fno-crash-diagnostics"
for f in diverge/c*.cpp mine2/*.cpp x-nttp-type.c++20.cpp x-partial-class.c++20.cpp sh/lost*.c++20.cpp t2/d6.cpp; do for l in 22 19; do
 for b in O N; do KILN_VERIFY_WRITTEN_REFS=1 timeout 60 ${!b} $F -fclang-compat=$l $f >$D/$b 2>&1; eval r$b=$?; done; n=$((n+1))
 if [ $rO != $rN ] || ! cmp -s $D/O $D/N; then bad=$((bad+1)); echo "DIFF $f@$l rc $rO -> $rN"; diff $D/O $D/N | head -6; fi
done; done; echo "attack runs=$n differences=$bad"

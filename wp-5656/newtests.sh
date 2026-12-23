#!/bin/bash
# newtests.sh <bindir> <tag>: the new tests at 22 and 19
P=$B/wp-5656-probes; cd $B/worktrees/wp-5656
NEW="$(git diff --name-only --diff-filter=A 301d44dbb...HEAD -- tests; git ls-files -o --exclude-standard tests)"; NEW=$(echo "$NEW" | grep '\.cpp$' | sort -u)
: "${MINE:=$(echo "$NEW" | grep -E 'expr.typeid/(variable-|unevaluated-typeid)|capture/typeid-operand|variable-template-initializer-uses')}"
bash $P/corpus.sh $1/kiln++ $P/new22-$2.log $MINE; bash $P/corpus.sh $1/kiln++ $P/new19-$2.log --oracle clang++-19 $MINE
for l in 22 19; do grep "^FAIL\|^ERROR\|^test result" $P/new$l-$2.log; done

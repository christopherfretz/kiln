#!/bin/bash
# run.sh: the client's programs and this package's tests with each mark put back as on main
K=$B/target-wp-5610-mut/debug/kiln; B=$B/wp-5610-probes/mut/bin; mkdir -p $B; cp $K $B/kiln; ln -sfn kiln $B/kiln++
export LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64 KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
cd $B/worktrees/wp-5610
for m in "" KMUT_MEMBER=1 KMUT_NONMEMBER=1 KMUT_NODEFER=1 "KMUT_MEMBER=1 KMUT_NODEFER=1"; do for l in 22 19; do
 r=""; for p in min ne ne-global lt min-control; do env $m $B/kiln++ -fclang-compat=$l -std=c++20 -fsyntax-only $B/wp-5610-probes/client4/$p.cpp >/dev/null 2>&1 && r="$r $p:ok" || r="$r $p:REJ"; done; echo "[$m] $l $r"
 env $m $B/wp-5610-probes/bin/xtask test --compiler $B/kiln++ --oracle clang++-$l --filter nonmember-template tests/conformance/class.compare.secondary 2>&1 | grep -aE '^(FAIL|test result)' | cut -c1-150
done; done

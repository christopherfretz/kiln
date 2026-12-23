#!/bin/bash
# newtests.sh <kiln++>: the package's tests and their directories, kiln against each oracle, then clang itself
export LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64 KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
cd $B/worktrees/wp-5610; X=$B/wp-5610-probes/bin/xtask; D=tests/conformance
T="$D/class.compare.secondary $D/class.compare.default $D/class.eq $D/class.spaceship $D/over.match.oper $D/over.match.call $D/cpp.include/pch-defaulted-secondary-cmp-run.cpp $D/module.interface/image-defaulted-secondary-cmp-run.cpp $D/written_refs/token-less-cmp-secondary.cpp $D/written_refs/multiversion-skipped-version-routes.cpp"
f(){ grep -vE '^(PASS|SKIP|XFAIL)' | cut -c1-${W:-200} | tail -${N:-25}; }
for a in "--compiler $1 --oracle clang++-22" "--compiler $1 --oracle clang++-19" "--compiler $1 --oracle clang++-22 --bmi-kind 1" "--compiler $1 --oracle clang++-22 --bmi-kind 2 --bmi-image" "--compiler $1 --oracle clang++-22 --pch-diff snapshot" "--compiler clang++-22" "--compiler clang++-19"; do
 echo "## $a" | sed "s#$1#kiln++#"; $X test $a $T 2>&1 | f; done

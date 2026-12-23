P=$B/wp-5560-probes; cd $B/worktrees/wp-5560; ulimit -v 16777216; export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
f=tests/conformance/meta.reflection.extract/pointer-variable-closure-pointer.cpp
$P/bin/final/kiln++ --target=x86_64-unknown-linux-gnu -fsyntax-only -w -fclang-compat=22 -fkiln-written-ref-keys -fkiln-dump-written-refs -std=c++26 -freflection --gcc-toolchain=$B/gcc16/usr/local $f > $P/x.out 2>$P/x.err; echo "keys rc=$? $(wc -l < $P/x.out) $(head -c 200 $P/x.err)"
$P/bin/final/xtask test --compiler $P/bin/final/kiln++ --written-ref-keys-sweep $f 2>&1 | grep "^test result"
$P/bin/final/kiln++ -std=c++26 -freflection -fsyntax-only -fclang-compat=22 -fkiln-written-ref-keys -fkiln-dump-written-refs $P/lam.V55u/s.cpp | grep "cert="

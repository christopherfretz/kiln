// [stmt.expand]/5.3 (WP-4833): PGO counter generation for a destructuring
// expansion statement whose expansion-initializer contains a conditional
// expression (`?:`). The synthesized `auto&& [__u...]` decomposition variable
// must not carry `DeclFlags::IMPLICIT`, so `?:` owns its own counter:
// `@__profc__Z1gb` has 2 counters (entry + `?:`), and the true arm increments
// counter 1 (not counter 0).
// Clang 19 and 22 have no expansion statements to serve as oracle; expectations
// are pinned from `main`'s output in `crates/kiln_driver/tests/pgo_expansion.rs`.
//@ min-oracle: 23
//@ args: -std=c++26 -fprofile-instr-generate -Xclang -disable-llvm-passes
struct P {
  int x;
  long y;
};
P a{1, 2}, b{3, 4};

int g(bool c) {
  int s = 0;
  template for (auto e : c ? a : b) {
    s += e;
  }
  return s;
}

// [stmt.expand]/5.1 (WP-4833): PGO counter generation for an enumerating
// expansion statement with a conditional expression (`?:`) in its
// expansion-init-list.
// Clang 19 and 22 have no expansion statements to serve as oracle; expectations
// are pinned from `main`'s output in `crates/kiln_driver/tests/pgo_expansion.rs`.
//@ min-oracle: 23
//@ args: -std=c++26 -fprofile-instr-generate -Xclang -disable-llvm-passes
int g(bool c) {
  int s = 0;
  template for (auto e : {c ? 1 : 2, 3}) {
    s += e;
  }
  return s;
}

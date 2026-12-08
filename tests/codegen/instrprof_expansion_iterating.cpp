// [stmt.expand]/5.2 (WP-4833): PGO counter generation for an iterating
// expansion statement over a class range with constexpr `begin`/`end`, with
// conditional expressions (`?:`) in both the init-statement and the body.
// Clang 19 and 22 have no expansion statements to serve as oracle; expectations
// are pinned from `main`'s output in `crates/kiln_driver/tests/pgo_expansion.rs`.
//@ min-oracle: 23
//@ args: -std=c++26 -fprofile-instr-generate -Xclang -disable-llvm-passes
struct ConstRange {
  int data[2]{10, 20};
  constexpr const int *begin() const { return data; }
  constexpr const int *end() const { return data + 2; }
};

int g(bool c) {
  int s = 0;
  constexpr ConstRange r{};
  template for (int base = c ? 1 : 2; constexpr auto e : r) {
    s += c ? (base + e) : e;
  }
  return s;
}

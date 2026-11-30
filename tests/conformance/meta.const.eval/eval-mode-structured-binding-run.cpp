// [meta.const.eval], [expr.const]: a C++26 block-scope `constexpr` structured
// binding is re-run inline inside a non-manifest evaluation and must keep the
// manifest flag true for its initializer and restore the ambient flag on exit
// (WP-3795, docs/design/expr-eval.md §3.4 & §8.3).
//@ expect: run
//@ std: c++26
//@ requires: clang>=22
//@ skip(gcc): GCC 16.1 has no P2686 constexpr structured bindings
//@ stdout: 15 14
#include <cstdio>
#include <type_traits>

struct Pair { int a; int b; };
constexpr int rerun_sb() {
  constexpr auto [x, y] = Pair{std::is_constant_evaluated() ? 10 : 20, 3};
  return x + y + (std::is_constant_evaluated() ? 1 : 2);
}

static_assert(rerun_sb() == 14);

int main() {
  constexpr int manifest = rerun_sb();
  int runtime = rerun_sb();
  std::printf("%d %d\n", runtime, manifest);
}

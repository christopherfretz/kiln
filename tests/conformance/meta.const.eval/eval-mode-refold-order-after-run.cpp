// [meta.const.eval], [expr.const]/4: a failing `bi::CONST_LOCAL` trial on a
// potentially-constant local variable must still run `refold_var_init` so the
// TU-wide `LAX_READ` cache for `__builtin_constant_p` and codegen folds does
// not depend on evaluation order. Program B: `early = f<0>()` after `main`
// (WP-3795).
//@ expect: run
//@ stdout: 19 19
#include <cstdio>

int x = 5;
int sink = 0;

template <int>
constexpr int f() {
  const int cx = __builtin_is_constant_evaluated() ? x : 9;
  int b = __builtin_constant_p(cx);
  ++sink;
  return b * 10 + cx;
}

int main() {
  extern int early;
  std::printf("%d %d\n", early, f<0>());
}

int early = f<0>();

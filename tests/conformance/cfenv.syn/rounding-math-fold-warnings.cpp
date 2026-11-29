// [cfenv.syn], WP-3742: under `-frounding-math`, non-manifest folds decline
// inexact FP operations (`-Wconstant-conversion` does not fire), fold exact
// operations, and fold again under `#pragma STDC FENV_ROUND FE_TONEAREST`.
// Manifest constant expressions still evaluate in the default rounding mode.
//@ expect: compile-ok
//@ args: -std=c++20 -Wconstant-conversion -Wno-unknown-pragmas -frounding-math
//@ strict-diags
//@ diag: 15:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 23:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
constexpr double ce_rm = 1.0 / 3.0;
static_assert(ce_rm == 0.3333333333333333);

char rounding_math_fn() {
  char a = (int)(1.0 / 3.0 * 1000.0);
  char b = (int)(300.0 + 33.0);
  char c = 333 + ((float)1.1 == 1.1f);
  char d = 333 + ((float)16777217 == 16777216.0f);
  return a + b + c + d;
}

char nearest_override() {
#pragma STDC FENV_ROUND FE_TONEAREST
  char a = (int)(1.0 / 3.0 * 1000.0);
  return a;
}

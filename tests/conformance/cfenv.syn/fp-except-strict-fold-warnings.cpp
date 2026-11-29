// [cfenv.syn], WP-3742: under `-ffp-exception-behavior=strict`, non-manifest
// folds decline FP operations that raise exceptions (inexact, overflow,
// division by zero, unordered NaN comparison), while folding exact operations.
// Manifest constant expressions are unaffected.
//@ expect: compile-ok
//@ args: -std=c++20 -Wconstant-conversion -ffp-exception-behavior=strict
//@ strict-diags
//@ diag: 16:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
constexpr double ce_strict = 1.0 / 3.0;
static_assert(ce_strict == 0.3333333333333333);

char strict_fn() {
  char a = (int)(1.0 / 3.0 * 1000.0);
  char b = 333 + (1e308 * 10.0 > 0.0);
  char c = 333 + (__builtin_nan("") < 1.0);
  char d = (int)(300.0 + 33.0);
  return a + b + c + d;
}

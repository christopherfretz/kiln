// [cfenv.syn], C23 7.6.1, WP-3742: non-manifest folds (`if`,
// `__builtin_constant_p`) under `#pragma STDC FENV_ACCESS ON` decline inexact
// and exception-raising FP operations while folding exact results, scopes
// after `FENV_ACCESS OFF`, block-scoped `ON`/`OFF`, and static-storage
// initializers. Compared with clang 22's IR.
//@ expect: ir
//@ requires: clang>=22
//@ args: -std=c++20
#pragma STDC FENV_ACCESS ON
double static_global = 1.0 / 3.0;

int fenv_inexact_if() {
  if (1.0 / 3.0 == 0.3333333333333333)
    return 1;
  return 2;
}

int fenv_exact_if() {
  if (1.0 + 1.0 == 2.0)
    return 1;
  return 2;
}

int fenv_nan_if() {
  if (__builtin_nan("") < 1.0)
    return 1;
  return 2;
}

int fenv_bcp_inexact() { return __builtin_constant_p(1.0 / 3.0); }
int fenv_bcp_exact() { return __builtin_constant_p(1.0 + 1.0); }

#pragma STDC FENV_ACCESS OFF
int after_off_if() {
  if (1.0 / 3.0 == 0.3333333333333333)
    return 1;
  return 2;
}

int block_on_off() {
  int r = 0;
  {
#pragma STDC FENV_ACCESS ON
    if (1.0 / 3.0 == 0.3333333333333333)
      r += 1;
    {
#pragma STDC FENV_ACCESS OFF
      if (1.0 / 3.0 == 0.3333333333333333)
        r += 10;
    }
  }
  return r;
}

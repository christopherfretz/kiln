// C23 7.6.1, WP-3742: in C23 under `#pragma STDC FENV_ACCESS ON`, static-storage
// initializers still constant-initialize in the default rounding mode, while
// non-manifest folds inside a function decline inexact FP operations and fold
// exact ones. Compared with clang 22's IR.
//@ expect: ir
//@ requires: clang>=22
//@ args: -std=c23
#pragma STDC FENV_ACCESS ON
double static_global = 1.0 / 3.0;
int static_bcp = __builtin_constant_p(1.0 / 3.0);

double static_local_fn(void) {
  static double sl = 1.0 / 3.0;
  return sl;
}

int c23_bcp_inexact(void) { return __builtin_constant_p(1.0 / 3.0); }
int c23_bcp_exact(void) { return __builtin_constant_p(1.0 + 1.0); }

int c23_if_inexact(void) {
  if (1.0 / 3.0 == 0.3333333333333333)
    return 1;
  return 2;
}

int c23_if_exact(void) {
  if (1.0 + 1.0 == 2.0)
    return 1;
  return 2;
}

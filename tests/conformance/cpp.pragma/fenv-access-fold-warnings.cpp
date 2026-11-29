// [cfenv.syn], C23 7.6.1, WP-3742: non-manifest speculative folds
// (`-Wconstant-conversion`) decline floating-point expressions whose result
// depends on the dynamic FP environment (`#pragma STDC FENV_ACCESS ON`,
// `#pragma clang fp exceptions(strict|maytrap)`), while folding exact results,
// expressions outside the pragma's scope, and directed `#pragma STDC FENV_ROUND`
// modes alone. Manifest contexts (`constexpr`, `static_assert`) are unchanged.
//@ expect: compile-ok
//@ args: -std=c++20 -Wconstant-conversion -Wno-unknown-pragmas
//@ strict-diags
//@ diag: 19:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 26:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 35:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 44:14 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 47:16 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 58:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 65:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
//@ diag: 71:12 warning "implicit conversion from 'int' to 'char' changes value from 333 to 77 [-Wconstant-conversion]"
char default_inexact() {
  char c = (int)(1.0 / 3.0 * 1000.0);
  return c;
}

#pragma STDC FENV_ACCESS ON
char fenv_inexact() {
  char c = (int)(1.0 / 3.0 * 1000.0);
  char e = (int)(300.0 + 33.0);
  char n = 333 + (__builtin_nan("") < 1.0);
  return c + e + n;
}
constexpr double ce_fenv = 1.0 / 3.0;
static_assert(ce_fenv == 0.3333333333333333);

#pragma STDC FENV_ACCESS OFF
char after_off() {
  char c = (int)(1.0 / 3.0 * 1000.0);
  return c;
}

char block_scoped() {
  char r = 0;
  {
#pragma STDC FENV_ACCESS ON
    char a = (int)(1.0 / 3.0 * 1000.0);
    char b = (int)(300.0 + 33.0);
    {
#pragma STDC FENV_ACCESS OFF
      char c = (int)(1.0 / 3.0 * 1000.0);
      r += c;
    }
    r += a + b;
  }
  return r;
}

char strict_except_block() {
#pragma clang fp exceptions(strict)
  char a = (int)(1.0 / 3.0 * 1000.0);
  char b = (int)(300.0 + 33.0);
  return a + b;
}

char maytrap_except_block() {
#pragma clang fp exceptions(maytrap)
  char a = (int)(1.0 / 3.0 * 1000.0);
  char b = (int)(300.0 + 33.0);
  return a + b;
}

char round_up_alone() {
#pragma STDC FENV_ROUND FE_UPWARD
  char c = (int)(1.0 / 3.0 * 1000.0);
  return c;
}

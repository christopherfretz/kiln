// [expr.prim.lambda.closure], Itanium mangling (WP-3956): lambdas inside
// namespace-scope alias templates (`ns::A<int>`, `ns::B<int>`) and variable
// template declared types (`ns::vt1<int>`, `ns::vt2<int>`) are parented and
// numbered at the use site (not the template's namespace), so two TUs defining
// distinct templates in the same namespace never collide on a shared
// `linkonce_odr @_ZNK2nsUlvE_clEv` symbol.
//@ std: c++20
//@ expect: run
//@ unit: Inputs/alias-decltype-tu1.cpp
//@ unit: Inputs/alias-decltype-tu2.cpp
//@ stdout: 3 4 3 4 10 20
extern "C" int printf(const char *, ...);
int one();
int two();
int one_inline_call();
int two_inline_call();
int one_vt();
int two_vt();

int main() {
  int a = one();
  int b = two();
  int ai = one_inline_call();
  int bi = two_inline_call();
  int v1 = one_vt();
  int v2 = two_vt();
  printf("%d %d %d %d %d %d\n", a, b, ai, bi, v1, v2);
  return (a == 3 && b == 4 && ai == 3 && bi == 4 && v1 == 10 && v2 == 20) ? 0 : 1;
}

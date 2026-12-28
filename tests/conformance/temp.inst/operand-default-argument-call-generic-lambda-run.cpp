// [temp.inst]/12, [expr.context], [basic.def.odr]/8 (WP-6464): `f<4>()` is called in the default
// argument of a plain lambda in an unevaluated operand in the default argument of a generic lambda.
// kiln starts `v<4>` once, as clang 19 does; clang 22 and GCC 13, 14 and 16 start nothing
// (docs/status/deviations.md). A template argument there starts nothing
// (template-argument-use-declarator-run.cpp).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 starts nothing, clang 19 starts it
//@ skip(gcc): GCC 13, 14 and 16 start nothing
int started;
int start(int i) {
  ++started;
  return i;
}
template <int N> int v = start(N);
template <int N> int f() { return v<N>; }
int nested() {
  return [](auto, int i = sizeof(decltype([](int j = f<4>()) { return j; }))) { return i; }(0);
}
int main() { return nested() != 1 || started != 1; }

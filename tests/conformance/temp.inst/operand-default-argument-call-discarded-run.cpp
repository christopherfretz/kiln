// [temp.inst]/12, [stmt.if]/2, [basic.def.odr]/8 (WP-6464): `f<4>()` is called in the default
// argument of a generic lambda whose closure type is called in a discarded statement. kiln starts
// `v<4>` once, as clang 19 and GCC 13, 14 and 16 do; clang 22 starts nothing. The same lambda in no
// operand starts it too (docs/status/deviations.md).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 starts nothing, clang 19 starts it
int started;
int start(int i) {
  ++started;
  return i;
}
template <int N> int v = start(N);
template <int N> int f() { return v<N>; }
int discarded() {
  if constexpr (false) {
    (void)(decltype([](auto, int i = f<4>()) { return i; }){}(0));
  }
  return 1;
}
int main() { return discarded() != 1 || started != 1; }

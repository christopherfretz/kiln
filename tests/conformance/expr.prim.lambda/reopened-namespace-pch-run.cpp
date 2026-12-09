// [expr.prim.lambda.closure], Itanium C++ ABI §5.1.8 (WP-4861): when a
// namespace is opened in a precompiled header and reopened in the consumer TU,
// both reopenings share the primary namespace's closure-numbering stream
// persisted in the PCH snapshot, producing distinct symbols and results.
//
// Deviation (docs/status/deviations.md, WP-4861): clang 19 and 22 restart
// numbering in the consumer's reopening and collide at `_ZNK1NUlvE_clEv`.
//@ std: c++23
//@ pch: Inputs/reopened-namespace-pch.h
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 collide reopened-namespace closures across PCH at _ZNK1NUlvE_clEv (docs/status/deviations.md)
namespace N {
template <class T = decltype([] { return 2; })> struct B {
  int f() { return T{}(); }
};
extern "C++" {
template <class T> using LA = decltype([] { return 3; });
}
} // namespace N

template <class U> int tf() { return N::LA<U>{}(); }

int main() {
  return (N::fa() * 100 + N::B<>{}.f() * 10 + tf<int>()) == 123 ? 0 : 1;
}

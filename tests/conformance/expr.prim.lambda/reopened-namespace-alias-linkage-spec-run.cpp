// [expr.prim.lambda.closure], Itanium C++ ABI §5.1.8 (WP-4861): closures in a
// reopened namespace and closures formed via alias templates inside an
// `extern "C++" {}` block in a later reopening of that namespace share the
// namespace's primary (first) declaration numbering stream, producing distinct
// mangled names (`_ZNK1NUlvE_clEv` and `_ZNK1NUlvE0_clEv`) and distinct results.
//
// Deviation (docs/status/deviations.md, WP-4861): both clang 19 and clang 22
// key namespace closure numbering by the individual reopening `DeclContext`,
// colliding both closures at `_ZNK1NUlvE_clEv` and miscompiling to 11 instead
// of 12.
//@ std: c++23
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 collide reopened-namespace closures at _ZNK1NUlvE_clEv and miscompile to 11 instead of 12 (docs/status/deviations.md)
namespace N {
template <class T = decltype([] { return 1; })> struct A {
  int f() { return T{}(); }
};
} // namespace N

namespace N {
extern "C++" {
template <class T> using LA = decltype([] { return 2; });
}
} // namespace N

template <class U> int tf() { return N::LA<U>{}(); }

int main() { return (N::A<>{}.f() * 10 + tf<int>()) == 12 ? 0 : 1; }

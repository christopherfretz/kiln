// [expr.prim.lambda.closure], Itanium C++ ABI §5.1.8 (WP-4861): closures in a
// namespace and closures formed via alias templates inside an `extern "C++" {}`
// block nested in that namespace share the enclosing namespace's numbering
// stream, producing distinct mangled names (`_ZNK1NUlvE_clEv` and
// `_ZNK1NUlvE0_clEv`) and returning distinct results.
//
// Deviation (docs/status/deviations.md, WP-4861): clang 22 keys its closure
// numbering stream by the `LinkageSpec` `DeclContext`, colliding both closures
// at `_ZNK1NUlvE_clEv` and miscompiling `N::A<>{}.f() * 10 + tf<int>()` to 11
// instead of 12. Kiln unwraps transparent `LinkageSpec`/`Export` blocks at both
// compat 19 and compat 22, matching clang 19, GCC 16.1, and C++ semantics.
//@ std: c++23
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 collides both closures at _ZNK1NUlvE_clEv and miscompiles to 11 instead of 12 (docs/status/deviations.md)
namespace N {
template <class T = decltype([] { return 1; })> struct A {
  int f() { return T{}(); }
};
extern "C++" {
template <class T> using LA = decltype([] { return 2; });
}
} // namespace N

template <class U> int tf() { return N::LA<U>{}(); }

int main() { return (N::A<>{}.f() * 10 + tf<int>()) == 12 ? 0 : 1; }

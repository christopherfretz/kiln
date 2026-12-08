// [expr.prim.lambda.closure], Itanium C++ ABI §5.1.8 (WP-4861): closures in
// separate reopenings of the same namespace (ordinary, inline, nested `A::B`,
// and unnamed) share one numbering stream keyed by the namespace's primary
// (first) declaration, producing distinct mangled names and distinct results.
//
// Deviation (docs/status/deviations.md, WP-4861): both clang 19 and clang 22
// key namespace closure numbering per reopening, colliding both closures at
// `_ZNK1NUlvE_clEv` and miscompiling `N::A<>{}.f() * 10 + N::B<>{}.f()` to 11
// instead of 12.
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
template <class T = decltype([] { return 2; })> struct B {
  int f() { return T{}(); }
};
} // namespace N

namespace O {
inline namespace I {
template <class T = decltype([] { return 3; })> struct A {
  int f() { return T{}(); }
};
} // namespace I
} // namespace O

namespace O {
inline namespace I {
template <class T = decltype([] { return 4; })> struct B {
  int f() { return T{}(); }
};
} // namespace I
} // namespace O

namespace P {
namespace Q {
template <class T = decltype([] { return 5; })> struct A {
  int f() { return T{}(); }
};
} // namespace Q
} // namespace P

namespace P::Q {
template <class T = decltype([] { return 6; })> struct B {
  int f() { return T{}(); }
};
} // namespace P::Q

namespace {
template <class T = decltype([] { return 7; })> struct AnonA {
  int f() { return T{}(); }
};
} // namespace

namespace {
template <class T = decltype([] { return 8; })> struct AnonB {
  int f() { return T{}(); }
};
} // namespace

int main() {
  if (N::A<>{}.f() * 10 + N::B<>{}.f() != 12) return 1;
  if (O::A<>{}.f() * 10 + O::B<>{}.f() != 34) return 2;
  if (P::Q::A<>{}.f() * 10 + P::Q::B<>{}.f() != 56) return 3;
  if (AnonA<>{}.f() * 10 + AnonB<>{}.f() != 78) return 4;
  return 0;
}

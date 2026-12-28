// [stmt.if]/2, [temp.inst]/11 (WP-5852): what the default member initializers
// of a deep chain name is held back, once each, when the first use is in a
// discarded statement. With every mention kept the lists double (Chain) or
// quadruple (Twice) with each level: 7 GB and 3 GB here.
//@ expect: compile-ok
//@ std: c++20
//@ mem<=1024
//@ skip(clang): clang 22 needs minutes for each chain
template <int N> int f();

template <int N> struct Chain { int a = Chain<N - 1>{}.a + f<N>(); };
template <> struct Chain<0> { int a = 0; };

template <int N> struct Twice { int a = Twice<N - 1>{}.a + Twice<N - 1>{}.a + f<N>(); };
template <> struct Twice<0> { int a = 0; };

inline int discarded() {
  if constexpr (false) {
    Chain<29>{};
    Twice<15>{};
  }
  return 0;
}
int later() { return Chain<29>{}.a + Twice<15>{}.a; }

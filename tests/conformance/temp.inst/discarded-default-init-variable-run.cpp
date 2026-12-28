// [temp.inst]/7, [basic.def.odr]/8 (WP-5852): the initializer of a variable
// template specialization is instantiated once for all its uses, so what it
// names is defined and started also when the first use is a default member
// initializer in a discarded statement.
//@ expect: run
//@ std: c++17
//@ skip(clang): clang 22 discards the initializer too and leaves the later use an undefined reference
extern "C" int printf(const char *, ...);
int start(int n) { return n; }
template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);
template <int N> constexpr int *address(int *p = &X<N>::m) { return p; }
template <int N> constexpr int *direct = &X<N>::m;
template <int N> constexpr int *by_default = address<N>();
template <int N> struct S {
  static constexpr int *member = &X<N>::m;
};
struct A {
  template <int N> struct B { int *p = direct<N>; };
  template <int N> struct C { int *p = by_default<N>; };
  template <int N> struct D { int *p = S<N>::member; };
};
inline void discarded() {
  if constexpr (false) {
    A::B<1>{};
    A::C<2>{};
    A::D<3>{};
    (void)direct<4>;
    (void)by_default<5>;
  }
}
int main() {
  discarded();
  int got[] = {*direct<1>, *by_default<2>, *S<3>::member, *direct<4>, *by_default<5>};
  int bad = 0;
  for (int i = 0; i < 5; ++i)
    if (got[i] != i + 1) {
      printf("%d: %d\n", i + 1, got[i]);
      bad = 1;
    }
  return bad;
}

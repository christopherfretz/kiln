// [temp.param]/4, [temp.names]/3: `I<U *>::template D<int>` as a constant
// in a type-constraint may name a variable template of a specialization,
// also where `D` is a class template in scope, so it is no error where it
// is written (kiln reads a type there, WP-6284: a use of `g` fails).
// clang 19 and 22 accept it (WP-6030).
//@ expect: compile-ok
//@ std: c++20
template <class T, int N> concept S = N == 1;
template <class> struct D {};
template <class U> struct E { template <class> static constexpr int D = 1; };
template <class U> struct I : D<U> {
  template <S<E<U>::template D<int>> T> static int f(T) { return 1; }
  template <S<I<U *>::template D<int>> T> static int g(T) { return 1; }
};
template <> struct I<int *> { template <class> static constexpr int D = 1; };
int use = I<int>::f(0);

// [over.match.class.deduct]/3, [temp.over.link]/5: the guide of a member
// alias template whose argument for the class template holds a
// requires-expression naming the enclosing class's `O` and the guide's `T`.
// `O` reads the class's argument in either order of the requirements.
// `all` packs the answers for (O, T) = (Y, Y), (Y, Z), (Z, Y), (Z, Z):
// 1 where the guide is viable, 2 where it is not.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 calls the nested requirements non-constant; clang 22 takes the class's argument for `T` as well in A1, A4 and A5 ("because 'Yes<requires { requires sizeof(Y) == 2; requires sizeof(Y) == 1; }>::v' evaluated to false"); GCC 16.1 runs it
struct Y { char c[1]; using y = int; };
struct Z { char c[2]; using z = int; };
template <bool B> struct Yes { static constexpr bool v = B; };
template <class T, class F> requires F::v struct G { G(T) {} };

// True for O = Y, T = Z only.
#define T_O requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }
#define O_T requires { requires sizeof(O) == 1; requires sizeof(T) == 2; }
#define U_O requires(T t) { t.c; typename T::z; typename O::y; }
#define T1O requires { requires sizeof(T) == 1; requires sizeof(O) == 2; }

// The argument of an alias template.
template <class O> struct A1 {
  template <class T> using A = G<T, Yes<T_O>>;
  template <class T> using B = G<T, Yes<O_T>>;
  template <class T> using C = G<T, Yes<U_O>>;
  template <class T> using D = G<T, Yes<T1O>>;
};
// The default argument of a parameter of the alias template.
template <class O> struct A2 {
  template <class T, class F = Yes<T_O>> using A = G<T, F>;
  template <class T, class F = Yes<O_T>> using B = G<T, F>;
  template <class T, class F = Yes<U_O>> using C = G<T, F>;
  template <class T, class F = Yes<T1O>> using D = G<T, F>;
};
// The default argument of a parameter of the class template.
template <class O> struct A3 {
  template <class T, class F = Yes<T_O>> requires F::v struct K { K(T) {} };
  template <class T, class F = Yes<O_T>> requires F::v struct L { L(T) {} };
  template <class T, class F = Yes<U_O>> requires F::v struct M { M(T) {} };
  template <class T, class F = Yes<T1O>> requires F::v struct N { N(T) {} };
  template <class T> using A = K<T>;
  template <class T> using B = L<T>;
  template <class T> using C = M<T>;
  template <class T> using D = N<T>;
};
// An alias template of an alias template.
template <class O> struct A4 {
  template <class T> using A = typename A1<O>::template A<T>;
  template <class T> using B = typename A1<O>::template B<T>;
  template <class T> using C = typename A1<O>::template C<T>;
  template <class T> using D = typename A1<O>::template D<T>;
};
// Two enclosing levels.
struct W { char c[3]; };
template <class O> struct Out {
  template <class P> struct In {
    template <class T> using A = G<T, Yes<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; requires sizeof(P) == 3; }>>;
    template <class T> using B = G<T, Yes<requires { requires sizeof(P) == 3; requires sizeof(T) == 2; requires sizeof(O) == 1; }>>;
    template <class T> using C = G<T, Yes<requires(T t) { t.c; typename T::z; typename O::y; requires sizeof(P) == 3; }>>;
    template <class T> using D = G<T, Yes<requires { requires sizeof(T) == 1; requires sizeof(P) == 3; requires sizeof(O) == 2; }>>;
  };
};
template <class O> using A5 = typename Out<O>::template In<W>;

#define PICK(name, form)                                                              \
  template <template <class> class S, class O, class T>                              \
  auto name(int) -> decltype(typename S<O>::form(T{}), 1) { return 1; }                  \
  template <template <class> class S, class O, class T> int name(long) { return 2; }    \
  template <template <class> class S> int all_##name() {                                \
    return name<S, Y, Y>(0) * 1000 + name<S, Y, Z>(0) * 100 + name<S, Z, Y>(0) * 10 +   \
           name<S, Z, Z>(0);                                                            \
  }
PICK(a, A)
PICK(b, B)
PICK(c, C)
PICK(d, D)
template <template <class> class S> bool right() {
  return all_a<S>() == 2122 && all_b<S>() == 2122 && all_c<S>() == 2122 && all_d<S>() == 2212;
}
int main() {
  if (!right<A1>()) return 1;
  if (!right<A2>()) return 2;
  if (!right<A3>()) return 3;
  if (!right<A4>()) return 4;
  if (!right<A5>()) return 5;
  // Outside a template.
  A1<Y>::A g{Z{}};
  static_assert(__is_same(decltype(g), G<Z, Yes<true>>));
}

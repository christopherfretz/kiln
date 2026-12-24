// WP-6138 pins the present answers, which are wrong: a requires-expression
// that names `T` before the enclosing class's `O` waits for `T` in `M<O>`,
// and as a deduced argument of an alias template's guide it has lost the
// levels of `M<O>` ([over.match.class.deduct]/3, [expr.prim.req.general]/5).
// Where it is in the class's constraint the guide is never viable, and
// another overload is chosen. Each number packs the answers for (O, T) =
// (Y, Y), (Y, Z), (Z, Y), (Z, Z): 1 where the guide is viable, 2 where not.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 22 answers 2222 and 1222, clang 19 calls a requirement a non-constant expression; GCC 16.1 answers 2122 and 1222
struct Y { using x = int; char c[1]; };
struct Z { char c[2]; };
template <bool B> struct Yes { static constexpr bool v = B; };
#define SMALL_T_THEN_O requires(T u) { u.c; requires sizeof(u) == 1; typename O::x; }

template <class T, class F> requires F::v struct Constrained { Constrained(T) {} };
template <class O> struct Class {
  template <class T>
  using A = Constrained<T, Yes<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>>;
};
template <class O, class T> auto clazz(int) -> decltype(typename Class<O>::A(T{}), 1) { return 1; }
template <class O, class T> int clazz(long) { return 2; }

template <class O> struct Default {
  template <class T, bool B = SMALL_T_THEN_O> requires B struct G { G(T) {} };
  template <class Q> using A = G<Q>;
};
template <class O, class T> auto dflt(int) -> decltype(typename Default<O>::A(T{}), 1) { return 1; }
template <class O, class T> int dflt(long) { return 2; }

#define ALL(f) (f<Y, Y>(0) * 1000 + f<Y, Z>(0) * 100 + f<Z, Y>(0) * 10 + f<Z, Z>(0))
int main() {
  if (ALL(clazz) != 2222) return 1; // 2122 is right
  if (ALL(dflt) != 2222) return 2;  // 1222 is right
}

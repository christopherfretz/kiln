// [over.match.class.deduct]/3 with [expr.prim.req.general]/5: the guide of
// an alias template substitutes a requires-expression whole, although its
// first requirement still names a template parameter: in a deduced
// argument, where the alias template has its parameters in another order or
// uses one twice.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct Yes { static constexpr bool v = B; };
template <class T, class U, class F> struct G { G(T, U) {} };
template <class U, class T>
using Order = G<T, U, Yes<requires { requires sizeof(T) == 2; requires sizeof(U) == 1; }>>;
template <class T>
using Twice = G<T, T, Yes<requires { requires sizeof(T) == 2; typename Yes<(sizeof(T) > 1)>; }>>;

int main() {
  Order a(Z{}, Y{});
  static_assert(same<decltype(a), G<Z, Y, Yes<true>>>);
  Order b(Y{}, Z{});
  static_assert(same<decltype(b), G<Y, Z, Yes<false>>>);
  Twice c(Z{}, Z{});
  static_assert(same<decltype(c), G<Z, Z, Yes<true>>>);
}

// [over.match.class.deduct]/3 with [expr.prim.req.general]/5: the guide of
// an alias template substitutes a requires-expression whole, although its
// first requirement still names a template parameter: in the type of a
// constant parameter of the constructor template, which the alias template
// does not deduce.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 22 rejects the alias template's deduction with `sizeof(T) == 2 && sizeof(U) == 1` in place of the requires-expression too; clang 19 rejects the requires-expression
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;
struct Y { char c[1]; };
struct Z { char c[2]; };
template <int> struct Int {};
template <bool B> struct Select { using type = int; };
template <> struct Select<false> { using type = void *; };
template <class T> struct K {
  template <class U, typename Select<requires { requires sizeof(T) == 2; requires sizeof(U) == 1; }>::type N = 1>
  K(T, U, Int<N>) {}
};
template <class T> using Constant = K<T>;
template <class T, class U> constexpr auto constant(int) -> decltype(Constant(T{}, U{}, Int<3>{}), 1) { return 1; }
template <class T, class U> constexpr int constant(long) { return 2; }

int main() {
  Constant d(Z{}, Y{}, Int<3>{});
  static_assert(same<decltype(d), K<Z>>);
  static_assert(constant<Z, Y>(0) == 1 && constant<Y, Z>(0) == 2 && constant<Z, Z>(0) == 2);
}

// [over.match.class.deduct]/1.1 with [expr.prim.req.general]/5: a
// lambda-expression in a requires-expression of a constructor's clause,
// after a requirement that names `T`. The clause is checked for the guide
// with its arguments.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;
template <class T> struct G {
  G(T, int) requires(requires { requires 1 < sizeof(T *); []() requires(sizeof(T) == 2) {}(); }) {}
  G(...) {}
};
template <class T> G(T, long) -> G<char[7]>;
template <class T> struct H {
  H(T, int) requires(requires { requires 1 < sizeof(T *); requires [] { return sizeof(T) == 2; }(); }) {}
  H(...) {}
};
template <class T> H(T, long) -> H<char[7]>;
int main() {
  G a(Z{}, 1);
  static_assert(same<decltype(a), G<Z>>);
  H b(Z{}, 1);
  static_assert(same<decltype(b), H<Z>>);
  H c(Y{}, 1);
  static_assert(same<decltype(c), H<char[7]>>);
}

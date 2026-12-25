// [temp.res.general]/4 makes `typename` optional in a member declaration.
// `P<Q *>::R r` is deduced in the class with the pattern's argument, `P<Q>`,
// not in `P<Q *>` (WP-6539), so a constraint on `R` would be checked for the
// wrong class: the declaration is refused. The program is valid and clang 22
// and GCC accept it; the errors are to go with WP-6539.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): valid; pins an answer that is to change (WP-6539)
//@ diag: 30:61 error "no viable constructor or deduction guide for deduction of template arguments of 'P<Y *>::R'"
//@ diag: 31:78 error "no viable constructor or deduction guide for deduction of template arguments of 'E<decltype(sizeof(Y))>::R'"
//@ diag: 32:62 error "no viable constructor or deduction guide for deduction of template arguments of 'N<Y[1]>::R'"
//@ diag: 33:67 error "no viable constructor or deduction guide for deduction of template arguments of 'N<Y>::R'"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) == 1) struct R { int v = 12; R(T) {} };
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) == 1) struct R { int v = 5; R(T) {} };
};
template <class O> struct E {
  template <class T> requires(sizeof(O) == 1) struct R { int v = 12; R(T) {} };
};
template <> struct E<decltype(sizeof(0))> {
  template <class T> requires(sizeof(T) == 2) struct R { int v = 7; R(T) {} };
};
template <class O> struct N {
  template <class T> requires(sizeof(O) == 1) struct R { int v = sizeof(O); R(T) {} };
};
template <class Q> struct Partial { static inline P<Q *>::R r = Z{}; };
template <class Q> struct Explicit { static inline E<decltype(sizeof(Q))>::R r = Z{}; };
template <class Q> struct Primary { static inline N<Q[1]>::R r = Z{}; };
template <class A, class Q> struct Second { static inline N<Q>::R r = Z{}; };
template <class Q> struct Same { static inline N<Q>::R r = Z{}; };
template <class Q> struct Written { static inline P<Q *>::template R<Z> r = Z{}; };
static_assert(sizeof(Same<char>::r) == sizeof(int) && sizeof(Written<Y>::r) == sizeof(int));
int main() {
  Partial<Y> a;
  Explicit<Y> b;
  Primary<Y> c;
  Second<Z, Y> d;
  (void)a.r;
  (void)b.r;
  (void)c.r;
  (void)d.r;
}

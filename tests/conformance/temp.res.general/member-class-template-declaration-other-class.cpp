// [temp.res.general]/4 makes `typename` optional in a member declaration.
// `P<Q *>::R r` is deduced in the class with the pattern's argument, `P<Q>`,
// not in `P<Q *>` (WP-6539), so with a constraint on `R`, whatever it names,
// the declaration is refused. The program is valid and clang 22
// and GCC accept it; the errors are to go with WP-6539.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): valid; pins an answer that is to change (WP-6539)
//@ diag: 34:61 error "deduction of template arguments of the constrained member template 'P<Y *>::R' is not supported yet; write its template arguments"
//@ diag: 35:78 error "deduction of template arguments of the constrained member template 'E<decltype(sizeof(Y))>::R' is not supported yet; write its template arguments"
//@ diag: 36:62 error "deduction of template arguments of the constrained member template 'N<Y[1]>::R' is not supported yet; write its template arguments"
//@ diag: 37:67 error "deduction of template arguments of the constrained member template 'N<Y>::R' is not supported yet; write its template arguments"
//@ diag: 38:57 error "deduction of template arguments of the constrained member template 'W<Y *>::R' is not supported yet; write its template arguments"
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
template <class O> struct W {
  template <class T> requires(sizeof(T) == 2) struct R { int v = sizeof(O); R(T) {} };
};
template <class Q> struct Partial { static inline P<Q *>::R r = Z{}; };
template <class Q> struct Explicit { static inline E<decltype(sizeof(Q))>::R r = Z{}; };
template <class Q> struct Primary { static inline N<Q[1]>::R r = Z{}; };
template <class A, class Q> struct Second { static inline N<Q>::R r = Z{}; };
template <class Q> struct Own { static inline W<Q *>::R r = Z{}; };
template <class Q> struct Same { static inline N<Q>::R r = Z{}; };
template <class Q> struct Written { static inline P<Q *>::template R<Z> r = Z{}; };
static_assert(sizeof(Same<char>::r) == sizeof(int) && sizeof(Written<Y>::r) == sizeof(int));
int main() {
  Partial<Y> a;
  Explicit<Y> b;
  Primary<Y> c;
  Second<Z, Y> d;
  Own<Y> e;
  (void)a.r;
  (void)b.r;
  (void)c.r;
  (void)d.r;
  (void)e.r;
}

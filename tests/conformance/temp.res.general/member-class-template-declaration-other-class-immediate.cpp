// [temp.deduct.general]/8: a deduction that kiln cannot do in the class the
// qualifier names (WP-6539) is an error in an immediate context too. As a
// substitution failure it would choose the fallback without a message. An
// unsatisfied constraint of that class is one.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): valid; pins an answer that is to change (WP-6539)
//@ diag: 23:61 error "deduction of template arguments of the constrained member template 'P<Y &&>::R' is not supported yet; write its template arguments"
//@ diag: 25:61 error "deduction of template arguments of the constrained member template 'P<Y &&>::R' is not supported yet; write its template arguments"
//@ diag: 26:50 error "deduction of template arguments of the constrained member template 'P<Y &&>::R' is not supported yet; write its template arguments"
//@ diag: 31:41 error "deduction of template arguments of the constrained member template 'M<decltype(n)>::G' is not supported yet; write its template arguments"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) >= 1) struct R { R(T) {} };
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) == 8) struct R { R(T) {} };
};
template <class O> struct M {
  template <class T> requires(sizeof(O) >= 1) struct G { G(T) {} };
};
template <class Q> constexpr int returned(int, decltype(new P<Q &&>::R(Z{})) = nullptr) { return 1; }
template <class Q> constexpr int returned(...) { return 2; }
template <class Q> constexpr bool required = requires { new P<Q &&>::R(Z{}); };
template <class Q> concept Made = requires { new P<Q &&>::R(Z{}); };
template <class Q> requires Made<Q> constexpr int chosen(int) { return 1; }
template <class Q> constexpr int chosen(...) { return 2; }
template <class Q> struct Known {
  static constexpr int n = 1;
  static constexpr bool ok = requires { M<decltype(n)>::G(Z{}); };
};
template <class Q> constexpr bool unsatisfied = requires { new P<Q *>::R(Z{}); };
static_assert(!unsatisfied<Y>);
int a = returned<Y>(0);
bool b = required<Y>;
int c = chosen<Y>(0);
bool d = Known<Y>::ok;

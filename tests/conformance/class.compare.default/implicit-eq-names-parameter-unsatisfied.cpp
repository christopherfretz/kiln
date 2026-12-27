// [class.compare.default]/4, [over.match.viable]/3: a requires-clause that
// names a parameter and is not satisfied leaves the implicit `operator==`
// not viable, and the note gives the clause's own reason, as for the
// `operator<=>` (WP-5795).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 37:17 error "invalid operands to binary expression ('P<N>' and 'P<N>')"
//@ diag: 35:8 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 35:64 note "because 'w.t().m' would be invalid: no member named 'm' in 'N'"
//@ diag: 35:8 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 35:64 note "because 'w.t().m' would be invalid: no member named 'm' in 'N'"
//@ diag: 38:17 error "invalid operands to binary expression ('P<N>' and 'P<N>')"
//@ diag: 35:8 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 35:64 note "because 'w.t().m' would be invalid: no member named 'm' in 'N'"
//@ diag: 35:8 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 35:64 note "because 'w.t().m' would be invalid: no member named 'm' in 'N'"
//@ diag: 43:17 error "invalid operands to binary expression ('F<N>' and 'F<N>')"
//@ diag: 41:15 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 41:82 note "because 'y.t().m' would be invalid: no member named 'm' in 'N'"
//@ diag: 48:20 error "invalid operands to binary expression ('S<long>' and 'S<long>')"
//@ diag: 46:8 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 46:48 note "because 'sizeof (w) > sizeof(long)' (4 > 8) evaluated to false"
//@ diag: 46:8 note "candidate function (the implicit 'operator==' for this 'operator<=>)' not viable: constraints not satisfied"
//@ diag: 46:48 note "because 'sizeof (w) > sizeof(long)' (4 > 8) evaluated to false"
//@ diag: 49:20 error "invalid operands to binary expression ('S<long>' and 'S<long>')"
//@ diag: 46:8 note "candidate function not viable: constraints not satisfied"
//@ diag: 46:48 note "because 'sizeof (w) > sizeof(long)' (4 > 8) evaluated to false"
//@ diag: 46:8 note "candidate function (with reversed parameter order) not viable: constraints not satisfied"
//@ diag: 46:48 note "because 'sizeof (w) > sizeof(long)' (4 > 8) evaluated to false"
#include "../cmp.categories/Inputs/compare.h"
struct N {};
template<class T> struct P {
  int n; T t() const;
  auto operator<=>(const P& w) const requires requires { w.t().m; } = default;
};
bool p = P<N>{} == P<N>{};
bool q = P<N>{} != P<N>{};
template<class T> struct F {
  int n; T t() const;
  friend auto operator<=>(const F& x, const F& y) requires requires { x.n; y.t().m; } = default;
};
bool f = F<N>{} == F<N>{};
template<class T> struct S {
  int n;
  auto operator<=>(const S& w) const requires (sizeof(w) > sizeof(T)) = default;
};
bool s = S<long>{} == S<long>{};
bool l = S<long>{} < S<long>{};

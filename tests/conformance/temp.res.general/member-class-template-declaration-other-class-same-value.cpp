// [temp.res.general]/4: `P<Q &&>::R r` in a member declaration is valid.
// Both classes come from the primary template and the constraint holds for
// both, so deducing in the wrong one, `P<Q>` (WP-6539), gave the right type
// by chance. kiln cannot tell and refuses; clang 22 and GCC accept, with 12.
// The error is to go with WP-6539.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): valid; pins an answer that is to change (WP-6539)
//@ diag: 18:61 error "deduction of template arguments of the constrained member template 'P<Y &&>::R' is not supported yet; write its template arguments"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 12; R(T) {} };
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 5; R(T) {} };
};
template <class Q> struct Rvalue { static inline P<Q &&>::R r = Z{}; };
int main() { return Rvalue<Y>::r.v == 12 ? 0 : 1; }

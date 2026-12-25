// [over.match.class.deduct]/1: a member declaration that is ill-formed for
// the class its qualifier names gets the error for that class, not the one
// for a deduction that kiln does not support yet (WP-6539).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 20:65 error "no viable constructor or deduction guide for deduction of template arguments of 'P<Y *>::R'"
//@ diag: 21:64 error "no viable constructor or deduction guide for deduction of template arguments of 'P<Y &&>::R'"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) == 1) struct R { int v = 12; R(T) {} };
  template <class T> requires(sizeof(O) == 1) struct S { int v = 12; S(T) {} };
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) == 8) struct R { int v = 5; R(T) {} };
  struct S { char c[7]; S(Z) {} };
};
template <class Q> struct NoTemplate { static inline P<Q *>::S r = Z{}; };
static_assert(sizeof(NoTemplate<Y>::r) == 7);
template <class Q> struct Unsatisfied { static inline P<Q *>::R r = Z{}; };
template <class Q> struct NotViable { static inline P<Q &&>::R r{Z{}, 1}; };
int main() {
  Unsatisfied<Y> a;
  NotViable<Y> b;
  (void)a.r;
  (void)b.r;
}

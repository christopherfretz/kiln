// [over.match.class.deduct]/1, [expr.prim.req.general]/5: a valid deduction
// whose implicit guide has a requires-expression naming the constructor's
// parameter first and the class's after it; in a trailing requires-clause
// and in the head.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
struct Y { using x = int; };
template <class T> struct G {
  template <class U> G(T, U) requires requires(U u) { u + 1; typename T::x; } {}
};
G g{Y(), 1};
static_assert(__is_same(decltype(g), G<Y>));

template <class T> struct H {
  template <class U> requires requires(U u) { u + 1; typename T::x; } H(T, U) {}
};
H h{Y(), 1};
static_assert(__is_same(decltype(h), H<Y>));

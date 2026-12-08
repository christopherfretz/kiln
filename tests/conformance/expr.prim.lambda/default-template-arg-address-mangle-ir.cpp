// [temp.param]/10, [expr.prim.lambda.closure]/2, [temp.deduct.funcaddr],
// Itanium ABI §5.1.8 (WP-4899): taking the address of a function template with
// a lambda in a default template argument (`decltype([]{})`) resolves once in
// the check pass and once in the perform pass, emitting the perform pass's
// closure discriminator (`_Z1hIiUlvE0_EiT_`, `_ZN1B1hIilNS_UlvE0_EEEDaT_T0_`)
// while direct calls (`_Z1hIiUlvE_EiT_`) and sibling lambdas stay aligned with
// clang 19 and clang 22.
//@ std: c++20
//@ expect: ir

inline auto sib_before = [] { return 1; };

template <class T, class U = decltype([] {})> int h(T) { return 1; }
int (*p1)(int) = &h<int>;
int (*p2)(double) = &h<double>;
int (*p3)(int) = &h;
int call_h() { return h<int>(1) + h(1); }

inline auto sib_after = [] { return 2; };

namespace A {
template <class T, class U = decltype([] {})> auto f(T) { return 1; }
} // namespace A

namespace B {
template <class T, class U, class V = decltype([] {})>
constexpr auto f(T, U) {
  return 2;
}
} // namespace B

using namespace A;
using namespace B;
constexpr int (*fp_direct)(int, long) = &B::f<int, long>;
constexpr int (*fp_retarget)(int, long) = &f<int>;

struct C {
  template <class T, class U = decltype([] {})> static int m(T) { return 3; }
};
int (*cm1)(int) = &C::m<int>;
int (*cm2)(double) = &C::m;

namespace Dfl {
template <class T, class U = decltype([] {})> int g(T) { return 4; }
using FP = int (*)(int);
using FR = int (&)(int);
int f_exp(FP p = &g<int>) { return p(1); }
int f_ded(FP p = &g) { return p(1); }
int f_cref(const FP &p = &g<int>) { return p(1); }
int f_fref(FR r = g<int>) { return r(1); }
struct S {
  int m(FP p = &g<int>) { return p(1); }
};
struct N {
  FP p = &g<int>;
};
FP after = &g<int>;
} // namespace Dfl

int use() {
  Dfl::S s;
  Dfl::N n;
  return sib_before() + sib_after() + p1(1) + p2(1.0) + p3(1) + call_h()
       + fp_direct(1, 2L) + fp_retarget(1, 2L) + cm1(1) + cm2(1.0)
       + Dfl::f_exp() + Dfl::f_exp() + Dfl::f_ded() + Dfl::f_cref()
       + Dfl::f_fref() + s.m() + n.p(1) + Dfl::after(1);
}

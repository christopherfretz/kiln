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

int use() {
  return sib_before() + sib_after() + p1(1) + p2(1.0) + p3(1) + call_h()
       + fp_direct(1, 2L) + fp_retarget(1, 2L) + cm1(1) + cm2(1.0);
}

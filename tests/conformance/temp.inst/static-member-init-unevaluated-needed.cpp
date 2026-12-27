// [expr.const]/21-22, [temp.inst]/8: inside an unevaluated operand the
// initializer of a constexpr variable is still needed where a
// constant-expression reads it (a template argument, an array bound, the
// constant-expression of a nested declaration) and where the variable's
// own type is deduced from it (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13:43 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 13:43 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 13:43 error "static assertion failed due to requirement '3 < 0'"
//@ diag: 13:43 error "static assertion failed due to requirement '4 < 0'"
template <int> struct Box {};
template <int N> struct B { static_assert(N < 0); static constexpr int v = 5; };
template <int N> constexpr int bv = B<N>::v;
template <int N> const auto dv = B<N>::v;
using t1 = decltype(Box<bv<1>>{});
int s2 = sizeof(int[bv<2>]);
using t3 = decltype([] { static_assert(bv<3> == 5); return 0; }());
using t4 = decltype(dv<4>);

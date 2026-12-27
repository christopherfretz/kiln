// [expr.const]/21-22: in an unevaluated operand nothing is instantiated
// for a function that is not constexpr, a parenthesized initializer, a
// nested unevaluated operand or a constructor called with a list; each
// specialization fails if it is (WP-5599).
//@ expect: compile-ok
//@ std: c++20
template <int N> int nc() { static_assert(N < 0); return 5; }
template <int N> constexpr int bad() { static_assert(N < 0); return 5; }
template <int N> struct B { static_assert(N < 0); static constexpr int v = 5; };
template <int N> constexpr int bv = B<N>::v;
template <int N> struct Conv {
  constexpr operator int() const { static_assert(N < 0); return 5; }
};
struct Q { constexpr Q(int) {} };
template <int N> struct Cd { constexpr Cd(int) { static_assert(N < 0); } };
template <int N> struct Dd { constexpr Dd() { static_assert(N < 0); } };
template <int N> struct Dt { constexpr ~Dt() { static_assert(N < 0); } };

decltype(int{nc<1>()}) *p1;
decltype(char(bad<2>())) *p2;
decltype(char(bv<3>)) *p3;
decltype(int{sizeof(bv<4>) == 4}) *p4;
decltype(int{noexcept(bad<5>())}) *p5;
decltype(Q(bad<6>())) *p6;
decltype(bad<7>() + int{}) *p7;
decltype(int{1} + bv<8>) *p8;
// A constructor called with the elements is outside the list, and so are
// the conversions of its arguments.
decltype(Q{Conv<9>{}}) *p9;
decltype(Cd<10>{1}) *p10;
decltype(Dd<11>{}) *p11;
int take(Cd<12>);
int n12 = sizeof(take({1})) + sizeof(new Cd<13>{1});
decltype((Dt<14>(), 1)) *p14;

// [dcl.init.aggr]/5, [dcl.init.list]/3, [expr.const]/21: what initializing
// an element of an aggregate, an array or a scalar from a braced-init-list
// calls is needed for constant evaluation, in an unevaluated operand too:
// the conversion function, the constructor of a member and the destructor
// of a temporary (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 28:79 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '3 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '4 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '5 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '6 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '7 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '8 < 0'"
//@ diag: 29:80 error "static assertion failed due to requirement '11 < 0'"
//@ diag: 29:80 error "static assertion failed due to requirement '12 < 0'"
//@ diag: 30:61 error "static assertion failed due to requirement '13 < 0'"
//@ diag: 31:62 error "static assertion failed due to requirement '14 < 0'"
//@ diag: 31:62 error "static assertion failed due to requirement '15 < 0'"
//@ diag: 29:80 error "static assertion failed due to requirement '16 < 0'"
//@ diag: 29:80 error "static assertion failed due to requirement '17 < 0'"
//@ diag: 28:79 error "static assertion failed due to requirement '18 < 0'"
//@ diag: 31:62 error "static assertion failed due to requirement '19 < 0'"
#include <initializer_list>
struct A { int x; };
struct R { const int &r; };
template <int N> struct Conv { constexpr operator int() const { static_assert(N < 0); return 5; } };
template <int N> struct Ct { int x; constexpr Ct(int v) : x(v) { static_assert(N < 0); } };
template <int N> struct Dd { constexpr Dd() { static_assert(N < 0); } };
template <int N> struct Dt { constexpr ~Dt() { static_assert(N < 0); } };
template <class T> struct Has { T m; };
struct V { V(std::initializer_list<int>); };
using Arr = int[2];
int takea(A);
int takeh(Has<Ct<16>>);

decltype(int{Conv<1>{}}) *p1;
decltype(char{Conv<2>()}) *p2;
decltype(A{Conv<3>()}) *p3;
decltype(R{Conv<4>()}) *p4;
decltype(Arr{Conv<5>()}) *p5;
decltype(V{Conv<6>()}) *p6;
int n7 = sizeof(takea({Conv<7>()}));
decltype(new int{Conv<8>()}) p8;
decltype(Has<Ct<11>>{1}) *p11;
decltype(Has<Ct<12>>{{1}}) *p12;
decltype(Has<Dd<13>>{}) *p13;
decltype(Has<Dt<14>>{}) *p14;
int n15 = sizeof(A{(Dt<15>(), 1)});
int n16 = sizeof(takeh({1}));
template <class T> int f17() { return sizeof(Has<Ct<17>>{1}); }
template <class T> int f18() { return sizeof(A{Conv<17 + sizeof(T)>()}); }
int r18 = f18<char>();
decltype(Dt<19>{}) *p19;

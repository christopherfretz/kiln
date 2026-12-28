// [expr.const]/21: an element of a braced-init-list is potentially
// constant evaluated, also in an unevaluated operand, so a constexpr
// function or variable it names is instantiated there and the narrowing
// check ([dcl.init.list]/7) sees its value. Each row names a
// specialization nothing else uses (WP-5599).
//@ expect: compile-ok
//@ std: c++20
template <int N> constexpr int fn() { return N; }
template <int N> constexpr double dfn() { return N; }
template <int N> consteval int cfn() { return N; }
template <int N> constexpr int var = N;
template <int N> constexpr int varfn = fn<N>();
template <int N> struct S {
  int i = N;
  static constexpr int v() { return N; }
  constexpr int m() const { return N; }
  constexpr operator int() const { return N; }
  constexpr int operator+(int n) const { return N + n; }
  static constexpr int k = N;
  static const int ool;
};
template <int N> const int S<N>::ool = N;
template <int N> struct Lit { int x; constexpr Lit(int v) : x(v) {} };
struct A { char c; };
struct W { constexpr W(char) {} };
struct R { const char &r; };
struct Base { int x; constexpr Base(int v) : x(v) {} };
template <int N> struct Inh : Base { using Base::Base; };

// Every operand that is not evaluated.
decltype(char{fn<1>()}) *p1;
int n2 = sizeof(char{fn<2>()});
bool b3 = noexcept(char{fn<3>()});
template <int N> concept C4 = requires { char{fn<N>()}; };
static_assert(C4<4>);
template <int N, int = sizeof(char{fn<N>()})> int g5() { return 1; }
int r5 = g5<5>();
template <int N> auto g6() -> decltype(char{fn<N>()}) { return 'x'; }
char r6 = g6<6>();
template <class T> int g7() { return sizeof(char{fn<7>()}) + sizeof(T); }
int r7 = g7<int>();

// Every kind of entity.
decltype(char{S<10>::v()}) *p10;
decltype(char{S<11>{}.m()}) *p11;
decltype(char{int(S<12>{})}) *p12;
decltype(char{S<13>{} + 1}) *p13;
decltype(char{S<14>::k}) *p14;
decltype(char{S<15>::ool}) *p15;
decltype(char{Lit<16>{5}.x}) *p16;
decltype(char{Lit<17>(5).x}) *p17;
decltype(char{cfn<18>()}) *p18;
decltype(char{var<19>}) *p19;
decltype(char{varfn<20>}) *p20;
decltype(char{Inh<21>(5).x}) *p21;
decltype(char{S<22>{}.i}) *p22;
decltype(char{fn<23>() + 1}) *p23;
decltype(char{(0, fn<24>())}) *p24;
decltype(char{true ? fn<25>() : fn<26>()}) *p25;

// Every initialization a list performs.
decltype(W{fn<30>()}) *p30;
decltype(A{fn<31>()}) *p31;
decltype(A{.c = fn<32>()}) *p32;
decltype(R{fn<33>()}) *p33;
decltype(float{dfn<34>()}) *p34;
decltype(float{fn<35>()}) *p35;
using Arr = char[2];
decltype(Arr{fn<36>(), fn<37>()}) *p36;
struct Nest { A a; char b; };
decltype(Nest{{fn<38>()}, fn<39>()}) *p38;
char take(A);
decltype(take({fn<40>()})) *p40;
decltype(new char{fn<41>()}) p41;

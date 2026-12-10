// [expr.const]/13-14, [temp.arg.nontype] (C++23): positive controls ensuring
// ordinary function pointers, function references, member pointers, data
// member pointers, null pointers, inactive union members, and immediate-only
// local pointers inside consteval functions are all accepted.
//@ expect: compile-ok
//@ std: c++23

constexpr int f(int x) { return x + 1; }
int nf(int x) { return x + 2; }
template<class T> constexpr int g(T x) { return x + 3; }

struct S {
  int data = 7;
  constexpr int m(int x) const { return x + 4; }
  consteval int cm(int x) const { return x + 5; }
};

template<int(*)(int)> struct Y {};
template<int(&)(int)> struct Yr {};
template<int(S::*)(int) const> struct Ym {};
template<int S::*> struct Yd {};

Y<&f> y1;
Y<f> y2;
Y<&nf> y3;
Y<&g<int>> y4;
Y<nullptr> y5;
Yr<f> yr1;
Yr<nf> yr2;
Yr<g<int>> yr3;
Ym<&S::m> ym1;
Ym<nullptr> ym2;
Yd<&S::data> yd1;
Yd<nullptr> yd2;

struct W {
  int(*p)(int);
  int(S::*mp)(int) const;
  int S::*dp;
};
template<W> struct CW {};
CW<W{&f, &S::m, &S::data}> cw1;
CW<W{&g<int>, nullptr, nullptr}> cw2;
CW<W{nullptr, nullptr, nullptr}> cw3;

union U { int i; int(*p)(int); int(S::*mp)(int) const; };
template<U> struct CU {};
CU<U{.i = 1}> cu1;
constexpr U u1{.i = 2};

constexpr auto p1 = &f;
constexpr auto p2 = &g<int>;
constexpr int(&r1)(int) = f;
constinit int(*p3)(int) = &g<int>;

template<class T> void tmpl_ok() {
  Y<&g<int>> a;
  CW<W{&g<int>, &S::m, &S::data}> b;
  constexpr auto p = &g<int>;
  (void)a;
  (void)b;
  (void)p;
}
template void tmpl_ok<int>();

consteval int imm(int x) { return x * 2; }
consteval auto ret_imm() { return &imm; }
consteval auto ret_cm() { return &S::cm; }
consteval int ok_in_consteval() {
  auto p = &imm;
  auto mp = ret_cm();
  S s{};
  return p(3) + ret_imm()(4) + (s.*mp)(1);
}
static_assert(ok_in_consteval() == 20);

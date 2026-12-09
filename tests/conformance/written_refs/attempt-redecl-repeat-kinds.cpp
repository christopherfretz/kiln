// Repeated failed deductions whose lookup reaches another redeclaration of
// the same function between the attempts (WP-4985, spec/ast.md §18.14.12).
// Each `pN<...>(0)` pair repeats one `Deduction` identity; none of these keys
// is diverged:
// - p1: a plain function found by argument-dependent lookup, then defined;
// - p2: a static member function declared in its class, then defined out of
//   line (the row's entity is the declaration overload resolution saw);
// - p3: a static member function template declared in its class, then
//   defined out of line;
// - p4: a namespace function redeclared as a friend by an instantiated class
//   template between the attempts;
// - p5: a function found through a using-declaration whose target is defined
//   between the attempts (the route names the using-shadow both times);
// - p6: a function template named by a qualified call, then defined (the
//   qualified route keeps the declaration lookup saw at the definition);
// - p7: a redeclaration adds a default argument that leaves `k` not viable
//   for one argument: both runs fail at `k` alike, so the key is the same
//   (attempt-redecl-repeat-diverge.cpp q1 is the default that changes it);
// - p8: two overloads found by argument-dependent lookup, one of them
//   redeclared between the attempts (the routes match as a set).
// Redeclarations that change the outcome stay diverged:
// attempt-redecl-repeat-diverge.cpp.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-redecl-repeat-kinds.refs

namespace a {
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool p1(int) { return true; }
template <class T> constexpr bool p1(...) { return false; }
bool a1 = p1<a::K>(0);
namespace a { int g(const W &) { return 0; } }
bool a2 = p1<a::K>(0);

struct W2 { static int m(int *); };
template <class T, class = decltype(T::m(1.0))> constexpr bool p2(int) { return true; }
template <class T> constexpr bool p2(...) { return false; }
bool b1 = p2<W2>(0);
int W2::m(int *) { return 0; }
bool b2 = p2<W2>(0);

struct W3 { template <class U> static int mt(U); };
template <class T, class = decltype(T::mt(1), fail(*(const T *)nullptr))> constexpr bool p3(int) { return true; }
template <class T> constexpr bool p3(...) { return false; }
bool c1 = p3<W3>(0);
template <class U> int W3::mt(U) { return 0; }
bool c2 = p3<W3>(0);

namespace d {
struct K {};
int f(const K &, int *);
template <class U> struct F { friend int f(const K &, int *); };
}
template <class T, class = decltype(f(*(const T *)nullptr, 1.0))> constexpr bool p4(int) { return true; }
template <class T> constexpr bool p4(...) { return false; }
bool d1 = p4<d::K>(0);
template struct d::F<int>;
bool d2 = p4<d::K>(0);

namespace e0 { struct W {}; int u(const W &); }
namespace e { struct K {}; using e0::u; }
template <class T, class = decltype(u(*(const T *)nullptr))> constexpr bool p5(int) { return true; }
template <class T> constexpr bool p5(...) { return false; }
bool e1 = p5<e::K>(0);
namespace e0 { int u(const W &) { return 0; } }
bool e2 = p5<e::K>(0);

namespace f {
struct K {};
template <class T> struct O {};
template <class T> int h(const O<T> &);
}
template <class T, class = decltype(f::h(*(const T *)nullptr))> constexpr bool p6(int) { return true; }
template <class T> constexpr bool p6(...) { return false; }
bool f1 = p6<f::K>(0);
namespace f { template <class T> int h(const O<T> &) { return 0; } }
bool f2 = p6<f::K>(0);

namespace g {
struct K {};
int k(const K &, int, int);
}
template <class T, class = decltype(k(*(const T *)nullptr))> constexpr bool p7(int) { return true; }
template <class T> constexpr bool p7(...) { return false; }
bool g1 = p7<g::K>(0);
namespace g { int k(const K &, int, int = 0); }
bool g2 = p7<g::K>(0);

namespace h {
struct K {};
struct W1 {};
struct W2 {};
int ov(const W1 &);
int ov(const W2 &);
}
template <class T, class = decltype(ov(*(const T *)nullptr))> constexpr bool p8(int) { return true; }
template <class T> constexpr bool p8(...) { return false; }
bool h1 = p8<h::K>(0);
namespace h { int ov(const W1 &); }
bool h2 = p8<h::K>(0);

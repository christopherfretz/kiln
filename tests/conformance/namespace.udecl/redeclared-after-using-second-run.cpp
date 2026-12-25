// [namespace.udecl]/9 note 4: a using-declaration that names another
// using-declaration and is written after the redeclaration that adds the
// default argument (E, G), beside one written before it (E0), D's own, and one
// that names the base's function directly (F). Outside of templates all call
// m(int, int), as GCC does. In a template a member found through another
// using-declaration stays the one that using-declaration named, as clang has
// it: 2 for m(long) in all but F, so `twin` calls the class's own function; GCC
// 13 and 14 call m(int, int), and GCC 16.1 rejects `twin`. Argument-dependent
// lookup (`adl`) is open, WP-6341: clang and GCC call f(S, int, int). A
// namespace's function is called as outside of a template (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see what a redeclaration adds after the using-declaration
//@ stdout: D  outside 55 | 22 2 22 22
//@ stdout: E0 outside 55 | 22 2 22 22
//@ stdout: E  outside 55 | 22 2 22 22
//@ stdout: F  outside 55 | 55 5 55 55
//@ stdout: G  outside 55 | 22 2 22 22
//@ stdout: template first 2 2
//@ stdout: twin 7
//@ stdout: operator 5 | 2 2
//@ stdout: namespace 22 55 55
//@ stdout: block 55
// clang-format off
extern "C" int printf(const char *, ...);
struct B { int m(int, int); int m(long); static int s(int, int); static int s(long); };
struct D : B { using B::m; using B::s; };
struct E0 : D { using D::m; using D::s; };
template <class T> int first(T t) { return t.m(0); }
int B::m(int, int b = 5) { return b; }
int B::s(int, int b = 5) { return b; }
struct E : D { using D::m; using D::s; };
struct F : B { using B::m; using B::s; };
struct G : E0 { using E0::m; using E0::s; };
int B::m(long) { return 2; }
int B::s(long) { return 2; }
template <class C> struct Object { int m() { C c; return c.m(0); } int s() { return C::s(0); } };
template <class C, class T> struct Derived : C { int self() { return this->m(0); } int named() { return C::m(0); } };
#define TEST(C) \
template <class T> struct M##C { int m() { C c; return c.m(0); } int s() { return C::s(0); } int arg(T t) { C c; return c.m(t); } }; \
void run##C() { C c; M##C<int> m; Object<C> o; Derived<C, int> d; \
  printf("%-2s outside %d%d | %d%d %d %d%d %d%d\n", #C, c.m(0), C::s(0), m.m(), m.s(), m.arg(0), d.self(), d.named(), o.m(), o.s()); }
TEST(D) TEST(E0) TEST(E) TEST(F) TEST(G)

// A function of its own that takes the one argument: still accepted.
struct P { int m(int, int); };
struct Q : P { using P::m; };
int P::m(int, int b = 5) { return b; }
struct A : Q { using Q::m; int m(int) { return 7; } };
template <class T> int twin(T) { A a; return a.m(0); }

// The call operator.
struct H { int operator()(int, int); int operator()(long); };
struct I : H { using H::operator(); };
int H::operator()(int, int b = 5) { return b; }
int H::operator()(long) { return 2; }
struct J : I { using I::operator(); };
template <class T> int call(T) { J j; return j(0); }
template <class C> int call_dependent(C c) { return c(0); }

namespace p { struct S {}; int f(S, int, int); int f(S, long); int g(int, int); int g(long); }
namespace q { struct U : p::S {}; using p::f; using p::g; }
namespace p { int f(S, int, int b = 5) { return b; } int f(S, long) { return 2; } int g(int, int b = 5) { return b; } int g(long) { return 2; } }
namespace r { struct U : p::S {}; using q::f; using q::g; }
template <class T> int adl(T t) { return f(t, 0); }
template <class T> int argument(T t) { return r::g(t) * 10 + q::g(t); }
template <class T> int bound(T) { return r::g(0) * 10 + q::g(0); }
template <class T> int block(T t) { using q::g; return g(0) * 10 + g(t); }

int main() {
  runD(); runE0(); runE(); runF(); runG();
  printf("template first %d %d\n", first(E0()), first(E()));
  printf("twin %d\n", twin(0));
  printf("operator %d | %d %d\n", J()(0), call(0), call_dependent(J()));
  printf("namespace %d%d %d %d\n", adl(q::U()), adl(r::U()), bound(0), argument(0));
  printf("block %d\n", block(0));
}

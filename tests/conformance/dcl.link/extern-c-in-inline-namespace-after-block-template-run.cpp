// [dcl.link]/6: an extern "C" function or variable that an inline namespace
// declares at namespace scope, after a block declared it first. A block-scope
// declaration in a template of the enclosing namespace redeclares it, as in
// clang; GCC 14 and 16.1 declare the enclosing namespace's own function or
// variable. The first block is in the inline namespace, in another namespace or
// in the enclosing one. Each name is defined with C language linkage only, so a
// declaration of another entity does not link. WP-6270.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 3 1 1 2 1 / 4 5 / 6 7 8
extern "C" int printf(const char *, ...);
struct A {};

// First in a block of the inline namespace. The one function is found when the
// template is defined, the other when it is instantiated (its parameter type).
namespace a {
inline namespace i {
extern "C" void f() { int h(int); extern int v; int hc(A); }
extern "C" int h(int), v;
int hc(A); // keeps C language linkage
}
template <class T> int fn(T) { int h(int); return h(0); }
template <class T> int var(T) { extern int v; return v; }
}
namespace a {
template <class T> int cls(T x) { int hc(A); return hc(x); }
template <class T> int dep(T x) { int h(T); return h(x); }
template <class T> struct M { int fn() { int h(int); return h(0); } int var() { extern int v; return v; } };
int lam() { return [](auto x) { int h(int); return h(x); }(0); }
}

namespace b {
inline namespace i { inline namespace j { extern "C" { void g() { int k(int); extern int w; } int k(int); extern int w; } } }
template <class T> int fn(T) { int k(int); return k(0); }
template <class T> int var(T) { extern int w; return w; }
}

// First in a block elsewhere.
extern "C" void e() { int l(int); extern int x; }
namespace c {
extern "C" void g2() { int m(int); }
inline namespace i { extern "C" int l(int), x, m(int); }
template <class T> int fn(T) { int l(int); return l(0); }
template <class T> int var(T) { extern int x; return x; }
template <class T> int own(T) { int m(int); return m(0); }
}

extern "C" {
int h(int) { return 1; }
int v = 2;
int hc(A) { return 3; }
int k(int) { return 4; }
int w = 5;
int l(int) { return 6; }
int x = 7;
int m(int) { return 8; }
}

int main() {
  printf("%d %d %d %d %d %d %d / ", a::fn(0), a::var(0), a::cls(A()), a::dep(0), a::M<int>().fn(), a::M<int>().var(), a::lam());
  printf("%d %d / %d %d %d\n", b::fn(0), b::var(0), c::fn(0), c::var(0), c::own(0));
}

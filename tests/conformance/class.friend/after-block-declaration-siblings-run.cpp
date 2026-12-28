// [dcl.meaning.general]/2: after block-scope declarations of a function in two
// inline namespaces of a namespace, a friend or a definition qualified by that
// namespace redeclares the first, as in clang; GCC calls the name ambiguous.
// WP-5751.
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 1
#include <cstdio>
namespace a {
inline namespace i { int f() { int x(int) __asm__("l_first"); return x(0); } }
inline namespace j { void g() { int x(int) __asm__("l_none"); } }
}
int a::x(int) { return 1; }
namespace b {
int f() { int x(int) __asm__("l_outer"); return x(0); }
inline namespace j { void g() { int x(int) __asm__("l_none"); } }
}
struct S { friend int b::x(int); };
int b::x(int) { return 2; }
namespace c {
struct A {};
inline namespace i { void f() { int x(A) __asm__("l_adl"); } }
inline namespace j { void g() { int x(A) __asm__("l_none"); } }
struct B : A { friend int c::x(A); };
}
extern "C" int l_adl(c::A) { return 3; }
int main() { std::printf("%d %d %d %d\n", a::x(0), b::f(), x(c::B()), a::f()); }

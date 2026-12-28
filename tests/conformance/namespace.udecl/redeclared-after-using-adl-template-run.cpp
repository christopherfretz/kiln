// [namespace.udecl]/9 note 4, [temp.dep.candidate]: argument-dependent lookup
// with a dependent argument is repeated when the template is instantiated,
// and takes the declaration the using-declaration named, also when the
// function's own namespace is associated as well (`both`, `U`): f(S, long),
// as before WP-5941. GCC 13, 14 and 16.1 call f(S, int, int) in all of them,
// clang 22 and 19 where the own namespace is associated. Open, WP-6341
// (WP-5941 pins it). Outside of a template (`out`), and in one when nothing
// depends on a template parameter (`bound`), the default argument is used.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration through the using-declaration
//@ stdout: 55 55 | 2 2 | 2 2
// clang-format off
extern "C" int printf(const char *, ...);
namespace p { struct S {}; int f(S, int, int); int f(S, long); }
namespace q { struct U : p::S {}; struct V { operator p::S() const { return {}; } }; using p::f; }
namespace p { int f(S, int, int = 5); }
int out() { return f(q::U(), 0) * 10 + f(q::V(), 0); }
template <class T> int bound(T) { return f(q::U(), 0) * 10 + f(q::V(), 0); }
template <class T> int both(T t) { return f(q::U(), t); }
template <class T> int shadow(T t) { return f(q::V(), t); }
template <class T> int type(T t) { return f(t, 0); }
namespace p { int f(S, int, int b) { return b; } int f(S, long) { return 2; } }
int main() { printf("%d %d | %d %d | %d %d\n", out(), bound(0), both(0), shadow(0), type(q::U()), type(q::V())); }

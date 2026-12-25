// [dcl.fct.default]/4, [basic.scope.block], [namespace.memdef]/3: neither a
// block-scope declaration of the function nor a friend declaration in a class
// of another namespace gives the function a second scope, so the default
// argument the namespace adds after the using-declaration is used, as by
// GCC 13, 14 and 16.1 (WP-5941).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the default argument a redeclaration adds
//@ stdout: 5 5
// clang-format off
extern "C" int printf(const char *, ...);
namespace p { int f(int, int); int f(long); extern "C" int c(int, int); int c(long); }
namespace q { using p::f; using p::c; }
namespace p { inline void g() { int f(int, int); } }
namespace r { extern "C" { struct S { friend int c(int, int); }; } }
namespace p { int f(int, int b = 5) { return b; } int f(long) { return 2; } }
namespace p { extern "C" int c(int, int b = 5) { return b; } int c(long) { return 2; } }
int main() { printf("%d %d\n", q::f(0), q::c(0)); }

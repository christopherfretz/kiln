// [dcl.fct.default]/4, [basic.scope.block], [namespace.memdef]/3: neither a
// block-scope declaration of the function nor a friend declaration in a class
// of another namespace gives the function a second scope, so the default
// argument the namespace adds after the using-declaration is used, as by
// GCC 13, 14 and 16.1. An `extern "C"` variable declared in two namespaces
// has two scopes: the alignment read through the using-declaration stays that
// of the declaration it named (4), as in clang 22 and 19; GCC gives 16.
// Open, WP-6071 (WP-5941 pins it).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the default argument a redeclaration adds
//@ stdout: 5 5 4
// clang-format off
extern "C" int printf(const char *, ...);
namespace p { int f(int, int); int f(long); extern "C" int c(int, int); int c(long); extern "C" int al; }
namespace q { using p::f; using p::c; using p::al; }
namespace p { inline void g() { int f(int, int); } }
namespace r { extern "C" { struct S { friend int c(int, int); }; extern int al; } }
namespace p { int f(int, int b = 5) { return b; } int f(long) { return 2; } }
namespace p { extern "C" int c(int, int b = 5) { return b; } int c(long) { return 2; } }
namespace p { extern "C" alignas(16) int al; }
int main() { printf("%d %d %d\n", q::f(0), q::c(0), (int)__alignof__(q::al)); }
extern "C" { alignas(16) int al; }

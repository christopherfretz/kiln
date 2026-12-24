// [dcl.meaning.general]/3.5, [basic.scope.scope]/4: as in
// local-extern-inline-namespace-block-target-run.cpp, with the block-scope
// declaration of the enclosing namespace in a function template, which stands in
// a later part of the namespace than the inline namespace. WP-6270.
//@ expect: run
//@ strict-diags
//@ skip(clang): there clang names the inline namespace's function and variable if they are defined before the template
//@ stdout: 1 2 3 4
extern "C" int printf(const char *, ...);
struct A {};
namespace a { inline namespace i { void f() { int h(A); } int h(A) { return 1; } } }
namespace a { template <class T> int k(T) { int h(A); return h(A()); } template int k(int); int h(A) { return 2; } }
namespace b { inline namespace i { void f() { extern int x; } int x = 3; } }
namespace b { template <class T> int k(T) { extern int x; return x; } template int k(int); int x = 4; }
int main() { printf("%d %d %d %d\n", a::i::h(A()), a::k(0), b::i::x, b::k(0)); }

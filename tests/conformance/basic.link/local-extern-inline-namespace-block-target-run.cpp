// [dcl.meaning.general]/3.5, [basic.scope.scope]/4: the target scope of a
// block-scope declaration is the innermost enclosing namespace, so after a block
// of an inline namespace declared a function, one in the enclosing namespace
// declares another function, also where the inline namespace has declared its
// own at namespace scope since. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: 1 2 3 4
extern "C" int printf(const char *, ...);
struct A {};
namespace a { inline namespace i { void f() { int h(A); } int h(A) { return 1; } } }
namespace a { int k() { int h(A); return h(A()); } int h(A) { return 2; } }
namespace b { inline namespace i { void f() { extern int x; } int x = 3; } }
namespace b { int k() { extern int x; return x; } int x = 4; }
int main() { printf("%d %d %d %d\n", a::i::h(A()), a::k(), b::i::x, b::k()); }

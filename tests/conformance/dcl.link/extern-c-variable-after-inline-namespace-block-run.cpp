// [dcl.link]/6, [dcl.meaning.general]/3.5: a block-scope variable declaration in
// a namespace that has an extern "C" declaration of the variable redeclares it,
// also when a block of an inline namespace of it declared the variable first
// and when the namespace is reopened in between. WP-6270.
//@ expect: run
//@ strict-diags
//@ skip(clang): clang reads `_ZN1a1hE` when the block-scope declaration stands in a later part of the namespace than the extern "C" declaration
//@ stdout: 1 1 1 1 1 1 2 2
extern "C" int printf(const char *, ...);
namespace a { inline namespace i { extern "C" void f() { extern int h; } } }
namespace a { extern "C" int h; int same() { extern int h; return h; } }
namespace a {
int fn() { extern int h; return h; }
struct S { int m() { extern int h; return h; } };
int lam() { return [] { extern int h; return h; }(); }
template <class T> int tm(T) { extern int h; return h; }
}
namespace a { extern "C" int h; int again() { extern int h; return h; } }
extern "C" { int h = 1; }

namespace b { inline namespace i { inline namespace j { extern "C" { void g() { extern int k; } } } } }
namespace b { extern "C" int k; int same() { extern int k; return k; } }
namespace b { int fn() { extern int k; return k; } }
extern "C" { int k = 2; }

int main() {
  printf("%d %d %d %d %d %d %d %d\n", a::same(), a::fn(), a::S().m(), a::lam(), a::tm(0), a::again(), b::same(), b::fn());
}

// [dcl.link]/6, [dcl.meaning.general]/3.5: the first declaration of an
// extern "C" function or variable is in a block of a namespace that is no
// inline namespace of `a` or `b`. A block-scope declaration there redeclares
// the extern "C" declaration of the inline namespace, as it does when no block
// declared the entity (docs/status/deviations.md, WP-6316). WP-6270.
//@ expect: run
//@ strict-diags
//@ skip(clang): clang declares `a::h` and `b::v` there
//@ stdout: 1 2 / 1 2
extern "C" int printf(const char *, ...);
extern "C" void f() { int h(int); extern int v; }
namespace a { inline namespace i { extern "C" int h(int); } int g() { int h(int); return h(0); } }
namespace b { inline namespace i { extern "C" int v; } int g() { extern int v; return v; } }
namespace c { inline namespace i { extern "C" int h0(int), v0; } }
namespace c { int g() { int h0(int); return h0(0); } int k() { extern int v0; return v0; } }
extern "C" int h(int) { return 1; }
extern "C" { int v = 2; }
extern "C" int h0(int) { return 1; }
extern "C" { int v0 = 2; }
int main() { printf("%d %d / %d %d\n", a::g(), b::g(), c::g(), c::k()); }

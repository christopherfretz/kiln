//@ expect: run
//@ strict-diags
//@ skip(clang): clang and GCC reject the first, or declare a variable of the namespace
//@ stdout: 1 1 1
// [basic.scope.scope]/4: neither a class of the namespace, nor an enumerator that
// a using-declaration names, nor one of a sibling inline namespace is an entity of
// another kind that conflicts with a block-scope declaration in a template of the
// namespace: it redeclares the inline namespace's extern "C" variable. WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
inline namespace i { extern "C" void f0() { extern int x0; } extern "C" int x0; }
struct x0 {};
template <class T> int k(T) { extern int x0; return x0; }
}  // namespace a0
extern "C" { int x0 = 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { extern int x1; } extern "C" int x1; }
namespace b { enum E { x1 = 7 }; }
using b::x1;
template <class T> int k(T) { extern int x1; return x1; }
}  // namespace a1
extern "C" { int x1 = 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { extern int x2; } extern "C" int x2; }
inline namespace j { enum E { x2 = 7 }; }
template <class T> int k(T) { extern int x2; return x2; }
}  // namespace a2
extern "C" { int x2 = 1; }

int main() { printf("%d %d %d\n", a0::k(0), a1::k(0), a2::k(0)); }

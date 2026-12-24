// [dcl.link]/6: a block-scope declaration in a function template at global scope
// names the extern "C" variable of an inline namespace of the global namespace,
// whose first declaration is in a block there; it does not declare another
// variable at global scope, which would conflict with it. The declaration at
// namespace scope is written with extern "C" or without, and the block in a
// function with C language linkage or in a linkage specification. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: 1 2 3 4
extern "C" int printf(const char *, ...);
inline namespace q { extern "C" void f1() { extern int h1; } extern "C" int h1; }
inline namespace q { extern "C" void f2() { extern int h2; } extern int h2; }
extern "C" { inline namespace q { void f3() { extern int h3; } } }
inline namespace q { extern "C" int h3; }
extern "C" { inline namespace q { void f4() { extern int h4; } } }
inline namespace q { extern int h4; }
template <class T> int g1(T) { extern int h1; return h1; }
template <class T> int g2(T) { extern int h2; return h2; }
template <class T> int g3(T) { extern int h3; return h3; }
template <class T> int g4(T) { extern int h4; return h4; }
namespace z { extern "C" { int h1 = 1, h2 = 2, h3 = 3, h4 = 4; } }
int main() { printf("%d %d %d %d\n", g1(0), g2(0), g3(0), g4(0)); }

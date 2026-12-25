//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang's second note names the block-scope declaration
//@ diag: 15:24 error "redeclaration of 'v' with a different type: 'long' vs 'int'"
//@ diag: 13:37 note "previous declaration is here"
//@ diag: 16:10 error "redefinition of 'v'"
//@ diag: 13:37 note "previous definition is here"
// [basic.link]/11, [basic.scope.scope]/4: the declaration of the namespace is
// seen, although the inline namespace has declared the variable again. WP-6270.
namespace a {
inline namespace i { extern "C" void f() { extern int v; } }
extern "C" int v;
inline namespace i { extern "C" int v; }

long g() { extern long v; return v; }
enum E { v };
}

// [dcl.link]/6, [basic.link]/11: a namespace's extern "C" declaration of a
// function or variable that a block of another namespace declared first is the
// previous declaration of the namespace's block-scope declarations, and
// conflicts with another kind of entity. So is, in a reopened namespace, the
// namespace's own variable that a block of it declared first. WP-6270.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 23:17 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 22:30 note "previous declaration is here"
//@ diag: 24:15 error "redefinition of 'e'"
//@ diag: 22:38 note "previous definition is here"
//@ diag: 25:24 error "redeclaration of 'v' with a different type: 'long' vs 'int'"
//@ diag: 22:46 note "previous declaration is here"
//@ diag: 29:37 error "redeclaration of 'x' with a different type: 'int[4]' vs 'int[3]'"
//@ diag: 28:48 note "previous definition is here"
//@ diag: 33:58 error "redeclaration of 'y' with a different type: 'int[4]' vs 'int[3]'"
//@ diag: 32:69 note "previous definition is here"

extern "C" void f() { int h(int); int e(int); extern int v; }
namespace a {
              extern "C" int h(int), e(int), v;
long g() { long h(int); return h(1); }
     enum E { e };
long k() { extern long v; return v; }
}

namespace b { void f() { extern int x[]; } int x[3]; }
namespace b { void g() { extern int x[4]; } }

// The same in an inline namespace, reopened.
namespace c { inline namespace i { void f() { extern int y[]; } int y[3]; } }
namespace c { inline namespace i { void g() { extern int y[4]; } } }

// [dcl.meaning.general]/3, [basic.link]/8: a variable defined by a qualified
// name redeclares the variable that block-scope declarations in the namespace
// or its inline namespaces declared; an invalid one is no previous
// declaration, also for an unqualified definition. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 18:66 error "redeclaration of 'x' with a different type: 'long' vs 'int'"
//@ diag: 18:38 note "previous declaration is here"
//@ diag: 20:66 error "redeclaration of 'x' with a different type: 'long' vs 'int'"
//@ diag: 20:38 note "previous declaration is here"
//@ diag: 21:67 error "'x' declared as an array with a negative size"
//@ diag: 23:40 error "'x' declared as an array with a negative size"
namespace o1 { inline namespace i { void f() { extern int x; } void g() { extern int x; } } }
int o1::x = 1;
namespace o2 { void f() { extern int x; } inline namespace i { } }
int o2::x = 1;
namespace o3 { void f() { extern int x; } void g() { extern long x; } }
int o3::x = 1;
namespace o4 { void f() { extern int x; } void g() { extern long x; } int x = 1; }
namespace o5 { void f() { extern int x; } void g() { extern int x[-1]; } }
int o5::x = 1;
namespace o6 { void g() { extern int x[-1]; } int x = 1; }

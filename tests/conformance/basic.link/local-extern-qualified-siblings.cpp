// [dcl.meaning.general]/2 and /3, [basic.link]/8: block-scope declarations in
// two namespaces of an inline namespace set declare two variables, and a
// definition qualified by the enclosing namespace redeclares neither. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang calls it a redefinition as a different kind of symbol
//@ diag: 13:8 error "no member named 'x' in namespace 'a'"
//@ diag: 15:8 error "no member named 'x' in namespace 'b'"
//@ diag: 17:8 error "no member named 'x' in namespace 'c'"
//@ diag: 19:8 error "no member named 'x' in namespace 'd'"
namespace a { inline namespace i { void f() { extern int x; } } inline namespace j { void f() { extern int x; } } }
int a::x = 1;
namespace b { void f() { extern int x; } inline namespace j { void f() { extern int x; } } }
int b::x = 1;
namespace c { inline namespace j { void f() { extern int x; } } void f() { extern int x; } }
int c::x = 1;
namespace d { inline namespace i { void f() { extern int x; } } inline namespace j { void f() { extern long x; } } }
int d::x = 1;

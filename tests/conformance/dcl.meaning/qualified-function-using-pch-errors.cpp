// [dcl.meaning.general]/3: qualified function definition through a
// using-declaration loaded from a PCH prefix is diagnosed identically to
// source (WP-4597).
//@ expect: compile-fail
//@ strict-diags
//@ pch: Inputs/qualified_fn_using.h
//@ diag: 11:8 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 12:19 error "declaration conflicts with target of using declaration already in scope"

using namespace old;
B sub::f(C &c) { A a; return B(); }
acme::B old::sub::f(acme::C &c) { return acme::B(); }

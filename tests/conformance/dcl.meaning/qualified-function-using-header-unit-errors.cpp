// [dcl.meaning.general]/3: qualified function definition through a
// using-declaration imported from a C++20 header unit is diagnosed identically
// to source (WP-4597).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ args: -Wno-experimental-header-units
//@ header-unit: "Inputs/qualified_fn_using.h"
//@ two-step
//@ diag: 15:8 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 16:19 error "declaration conflicts with target of using declaration already in scope"

import "Inputs/qualified_fn_using.h";
using namespace old;
B sub::f(C &c) { A a; return B(); }
acme::B old::sub::f(acme::C &c) { return acme::B(); }

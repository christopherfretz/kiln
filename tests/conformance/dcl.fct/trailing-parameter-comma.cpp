// [dcl.fct]/1, WP-4541: a comma must be followed by a parameter or `...`.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 9:12 error "expected parameter declarator"
//@ diag: 10:27 error "expected parameter declarator"
//@ diag: 11:22 error "expected parameter declarator"

void f(int,);
typedef void Function(int,);
auto lambda = [](int,) {};

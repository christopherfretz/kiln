// [dcl.meaning.general]/3.1: a qualified declaration inhabits a namespace.
// Diagnose the qualified block declaration and recover in its local scope (WP-4026).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ xfail(kiln): WP-4026, the rejected qualifier supplies the parameter scope
//@ diag: 15:21 error "unknown type name 'HiddenParamType'; did you mean 'n::HiddenParamType'?"
//@ diag: 11:9 note "'n::HiddenParamType' declared here"
//@ diag: 15:19 error "definition or redeclaration of 'f' not allowed inside a function"
namespace n {
  using HiddenParamType = int;
  int f(int);
}
void outer() {
  extern int ::n::f(HiddenParamType bx);
}

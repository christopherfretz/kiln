// [dcl.meaning.general]/3.1: a qualified declaration inhabits a namespace.
// Diagnose the qualified block declaration and recover in its local scope (WP-4026).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 14:21 error "unknown type name 'HiddenParamType'"
//@ diag: 14:19 error "definition or redeclaration of 'f' not allowed inside a function"
namespace n {
  using HiddenParamType = int;
  int f(int);
}
namespace other { using HiddenParamType = float; }
void outer() {
  extern int ::n::f(HiddenParamType bx);
}

// [dcl.link]/6-7 (WP-3936): block-scope `extern` declaration inside
// `extern "C"` differing only in return type from an `extern "C"` declaration
// in another namespace (clang 22 spelling of
// extern-c-block-scope-ret-errors.cpp).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 12:50 error "conflicting types for 'f'"
//@ diag: 11:30 note "previous declaration is here"

namespace a { extern "C" int f(double); }
extern "C" { struct S { void g() { extern double f(double); } }; }

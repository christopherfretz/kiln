// [dcl.link]/6: control for WP-3921 — two external-linkage `extern "C"`
// definitions of the same name in different namespaces (including inside
// unnamed namespaces, which keep external C linkage in clang) are still
// redefinition errors.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:22 error "redefinition of 'f'"
//@ diag: 12:22 note "previous definition is here"
//@ diag: 15:34 error "redefinition of 'u'"
//@ diag: 14:34 note "previous definition is here"
extern "C" {
  namespace A { void f() {} }
  namespace B { void f() {} }
  namespace C { namespace { void u() {} } }
  namespace D { namespace { void u() {} } }
}

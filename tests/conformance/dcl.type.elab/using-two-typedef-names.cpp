// [dcl.type.elab], [namespace.udecl]. Clang names the last alias introduced through a using-declaration.
//@ expect: compile-fail
//@ std: c++20
//@ xfail(kiln): WP-6279 F25 follow-up, the diagnostic names the earlier typedef instead of the later type alias
//@ strict-diags
//@ diag: 12:30 error "type alias 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 10:22 note "declared here"
namespace N { struct S {}; }
namespace M { typedef N::S S; }
namespace M2 { using S = N::S; }
namespace a { using M::S; using M2::S; }
int f() { using a::S; struct S *p = 0; return !p; }

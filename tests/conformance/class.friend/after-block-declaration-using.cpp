// [namespace.udecl]/10: a friend that corresponds to the target of a
// using-declarator of its namespace is an error; it is then not compared with
// a block-scope declaration of the name, too. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang reports the conflicting block-scope declaration instead
//@ diag: 14:23 error "cannot befriend target of using declaration"
//@ diag: 11:19 note "target of using declaration"
//@ diag: 13:10 note "using declaration"
namespace o { int h(int); }
void f() { long h(int); }
using o::h;
struct S { friend int h(int); };

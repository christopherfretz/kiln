// [basic.link]/8: a qualified variable template does not redeclare a block-scope
// variable. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang 19 and 22 call it a redefinition as a different kind of symbol
//@ strict-diags
//@ diag: 13:26 warning "extra qualification on member 'v' [-Wextra-qualification]"
//@ diag: 13:26 error "no member named 'v' in the global namespace"
//@ diag: 14:27 error "no member named 'v' in namespace 'N'"
//@ diag: 15:27 error "no member named 'h' in namespace 'N'"
namespace N { void f() { extern int v; int h(int); } }
void f() { extern int v; int h(int); }
template <class T> int ::v = 1;
template <class T> int N::v = 1;
template <class T> int N::h = 1;

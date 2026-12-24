// [basic.link]/11, [basic.scope.scope]/4: the function that a block of an inline
// namespace declared does not stand for the enclosing namespace's own, which an
// enumerator of the same name conflicts with. WP-6270.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang finds the inline namespace's function alone and accepts the enumerator
//@ diag: 12:10 error "redefinition of 'h'"
//@ diag: 10:5 note "previous definition is here"
struct A {};
int h(A);
inline namespace i { void f() { int h(A); } int h(A); }
enum E { h };

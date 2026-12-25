//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang's notes name the namespace's declaration
//@ diag: 16:17 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 15:16 note "previous declaration is here"
//@ diag: 21:6 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 20:16 note "previous declaration is here"
//@ diag: 23:17 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 22:16 note "previous declaration is here"
// [basic.scope.scope]/4, [basic.link]/11: a block-scope declaration is compared
// with the newest declaration of the function, in a block or not, and one that is
// invalid does not hide the valid one of another block. WP-6270.
namespace a {
int h(int);
int g1() { int h(int); return h(1); }
int g2() { long h(int); return 1; }
}

namespace b {
int g1() { int h(int); return h(1); }
long h(int);
int g2() { int h(int); return h(1); }
int g3() { long h(int); return 1; }
}

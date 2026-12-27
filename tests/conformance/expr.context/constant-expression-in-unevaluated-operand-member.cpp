// [expr.prim.id.general]/4: a non-static data member may be named in an
// unevaluated operand, but an array bound there is a constant-expression
// of its own (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 9:47 error "invalid use of non-static data member 'm'"
struct W { int m; };
int ok = sizeof(W::m) + sizeof(int{W::m});
int a = sizeof(static_cast<int (*)[(0 && &(W::m)) + 1]>(nullptr));

// WP-4579, [dcl.constexpr]/1 and [dcl.inline]/6.
//@ expect: compile-fail
//@ std: c++14
//@ strict-diags
//@ diag: 10:18 error "redefinition of 'x'"
//@ diag: 9:14 note "previous definition is here"

struct S { static const int x; };
const int S::x = 1;
constexpr int S::x;

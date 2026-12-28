// [expr.prim.req.nested]/1, [temp.constr.op]/2: p1-skipped-operand-notes.cpp
// with a nested requirement that is not dependent (WP-5771).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 13:15 error "static assertion failed"
//@ diag: 13:15 note "because 'char' does not satisfy 'left'"
//@ diag: 12:55 note "because 'int' does not satisfy 'No'"
//@ diag: 10:33 note "because 'sizeof(int) == 99' (4 == 99) evaluated to false"
template <class T> concept No = sizeof(T) == 99;
template <class T> concept No2 = sizeof(T) == 98;
template <class T> concept left = requires { requires No<int> && No2<int>; };
static_assert(left<char>);

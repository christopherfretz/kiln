// [temp.inst]/5, [expr.const], WP-3978: a conflicting redeclaration diagnosed after substitution
// still permits constant evaluation when the declaration was formed.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 12:50 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 14:15 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 11:5 note "previous declaration is here"
//@ diag: 15:15 error "static assertion failed due to requirement 'f(1) == 2'"
//@ diag: 15:20 note "expression evaluates to '1 == 2'"
int q(int);
template <class T> constexpr int f(T x) { { long q(T); } return 1; }
static_assert(f(1.0) == 1);
static_assert(f(1) == 1);
static_assert(f(1) == 2);

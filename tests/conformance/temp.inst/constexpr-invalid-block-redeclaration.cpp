// [temp.inst]/5, [expr.const], WP-3978: a declaration that is already invalid in the pattern makes
// the specialization unavailable for constant evaluation.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 12:50 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 11:5 note "previous declaration is here"
//@ diag: 13:15 error "static assertion expression is not an integral constant expression"
//@ diag: 14:15 error "no matching function for call to 'f'"
//@ diag: 12:34 note "candidate template ignored: substitution failure [with T = int]"
int q(int);
template <class T> constexpr int f(T x) { { long q(int); } return 1; }
static_assert(f(1) == 1);
static_assert(f(1) == 2);

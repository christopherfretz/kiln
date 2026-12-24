// [namespace.udecl]/9 note 4: what a redeclaration after the
// using-declaration adds is not there before it: a call with too few
// arguments, the size of an array without a bound. Valid twins:
// redeclared-after-using-run.cpp and redeclared-after-using-agreed-run.cpp
// (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:22 error "no matching function for call to 'one'"
//@ diag: 13:5 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 19:18 error "invalid application of 'sizeof' to an incomplete type 'int[]'"
// clang-format off
namespace p {
int one(int, int);
extern int x[];
} // namespace p
namespace q {
using p::one; using p::x;
int early() { return one(0); }
int size = sizeof(x);
} // namespace q
namespace p {
int one(int, int = 5);
int x[3];
} // namespace p

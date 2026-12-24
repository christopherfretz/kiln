// [namespace.udecl]/9 note 4: what a redeclaration after the
// using-declaration adds is not there before it: a call with too few
// arguments, the size of an array without a bound. A block-scope
// redeclaration has no default arguments but its own
// ([dcl.fct.default]/4). Valid twins: redeclared-after-using-run.cpp and
// redeclared-after-using-agreed-run.cpp (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:22 error "no matching function for call to 'one'"
//@ diag: 16:5 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 22:18 error "invalid application of 'sizeof' to an incomplete type 'int[]'"
//@ diag: 31:15 error "too few arguments to function call, expected 2, have 1"
//@ diag: 30:7 note "'one' declared here"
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
int block() {
  int a = one(0);
  a += 1;
  int one(int, int);
  return one(0);
}
} // namespace p

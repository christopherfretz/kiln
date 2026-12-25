// A redeclaration at block scope has no default arguments but its own
// ([dcl.fct.default]/4), also with a using-declaration of the function
// around it (WP-5941). clang 22 and 19 and GCC reject it too.
//@ expect: compile-fail
//@ skip(clang): clang adds "did you mean '::p::one'?" to this diagnostic
//@ strict-diags
//@ diag: 22:15 error "too few arguments to function call, expected 2, have 1"
//@ diag: 21:7 note "'one' declared here"
namespace p {
int one(int, int);
}
namespace q {
using p::one;
}
namespace p {
int one(int, int = 5);
int block() {
  int a = one(0);
  a += q::one(0);
  // Hides both.
  int one(int, int);
  return one(0);
}
} // namespace p

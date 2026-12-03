// The GNU dialect makes the VLA extension default-off. The large
// decimal literal still has a default-on diagnostic.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=gnu++17 -Werror -Werror=vla-cxx-extension -Werror=gnu-statement-expression
//@ diag: 13:28 error "integer literal is too large to be represented in a signed integer type, interpreting as unsigned"
__extension__ int zero[0];
int f(int n) {
  __extension__ int a[n];
  return __extension__ ({ (void)a; 0; });
}
auto large = __extension__ 9223372036854775808;

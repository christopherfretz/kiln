// GNU __extension__ preserves default-on extension warnings and their notes.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ diag: 14:43 warning "ISO C++ requires field designators to be specified in declaration order; field 'b' will be initialized after field 'a'"
//@ diag: 14:35 note "previous initialization for field 'b' is here"
//@ diag: 15:47 warning "ISO C++ requires field designators to be specified in declaration order; field 'b' will be initialized after field 'a'"
//@ diag: 15:39 note "previous initialization for field 'b' is here"
//@ diag: 16:28 warning "integer literal is too large to be represented in a signed integer type, interpreting as unsigned"
//@ diag: 18:23 warning "variable length arrays in C++ are a Clang extension"
//@ diag: 18:23 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 17:14 note "declared here"
struct Pair { int a, b; };
__extension__ Pair reordered{.b = 1, .a = 2};
Pair unary = __extension__ (Pair{.b = 1, .a = 2});
auto large = __extension__ 9223372036854775808;
void vla(int n) {
  __extension__ int a[n];
  (void) a;
}

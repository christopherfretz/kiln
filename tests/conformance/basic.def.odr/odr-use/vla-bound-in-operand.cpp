// The bound of a variable length array type in an unevaluated operand is a
// full-expression of its own: the call is emitted, so the function is used.
// It was `not-used` until WP-5599.
//@ odr-uses: vla-bound-in-operand.odr
//@ args: -w
//@ std: c++20
static int next() { return 3; }
unsigned long f() { return sizeof(*(int (*)[next()])0); }

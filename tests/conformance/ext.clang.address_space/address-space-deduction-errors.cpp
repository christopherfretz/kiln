// Negative twins of address-space-deduction.cpp (WP-3800): an explicit
// address space on auto under a reference or pointer must match the
// initializer's space, AS1 auto&& is not a forwarding reference, and
// decltype(auto) keeps the address space (so a local automatic variable
// initialized from an address-space lvalue is rejected).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 15:41 error "variable 'r6' with type '__attribute__((address_space(2))) auto &' has incompatible initializer of type '__attribute__((address_space(1))) int'"
//@ diag: 16:41 error "variable 'p6' with type '__attribute__((address_space(2))) auto *' has incompatible initializer of type '__attribute__((address_space(1))) int *'"
//@ diag: 17:42 error "rvalue reference to type '__attribute__((address_space(1))) int' cannot bind to lvalue of type '__attribute__((address_space(1))) int'"
//@ diag: 18:27 error "automatic variable qualified with an address space"

__attribute__((address_space(1))) int g;
__attribute__((address_space(2))) auto &r6 = g;
__attribute__((address_space(2))) auto *p6 = &g;
__attribute__((address_space(1))) auto &&rr = g;
void f() { decltype(auto) x = g; }

// [expr.context], [temp.deduct.general]. Check the warning count in a lambda declarator.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wno-unused
//@ strict-diags
//@ requires: clang<22
//@ skip(gcc): Clang diagnostic policy
//@ xfail(kiln): WP-6464 follow-up, rebuilding the trailing return type repeats the null dereference warning
//@ diag: 11:53 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 11:53 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
template <class T> auto q(T) -> decltype([](int i = *(int *)nullptr) { return i; }(), 1) { return 1; }
int r = q(0);

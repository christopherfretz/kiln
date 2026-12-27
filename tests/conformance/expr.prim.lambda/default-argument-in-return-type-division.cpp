// [expr.context], [temp.deduct.general]. Check the warning count in a lambda declarator.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wno-unused
//@ strict-diags
//@ requires: clang>=22
//@ skip(gcc): Clang diagnostic policy
//@ xfail(kiln): WP-6464 follow-up, a local class member's default argument produces a division by zero warning
template <class T> void q(T) { auto l = [](int) -> decltype(({ struct L { int m(int i = 1 / 0) { return i; } }; 1; })) { return 1; }; }

// [class.abstract]/3: abstract-in-mem-initializer-array.cpp with a designated
// initializer: one error, for the temporary that the member binds to. clang
// rejects the designator instead and does not look at the element (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang says "field designator cannot initialize a non-class type 'Agg[1]'"
//@ strict-diags
//@ diag: 12:54 error "allocating an object of abstract class type 'const Z'"
//@ diag: 10:51 note "unimplemented pure virtual method 'f' in 'Z'"
struct Z { Z(int = 0); Z(const Z &); virtual void f() = 0; };
struct Agg { const Z &r; };
struct Designated { Agg a[1]; Designated() : a({.r = 1}) {} };

// [expr.const], [basic.start.static] (WP-6795): b[2].m shares its
// address and type with b[0].z[0].b. Check the initializer of s in IR.
//@ expect: ir
//@ std: c++20
//@ requires: clang>=22
//@ xfail(kiln): WP-6795, a start-up function initializes s at level 22
struct A { const int &r; constexpr A(const int &x) : r(x) {} };
struct T { char a[4]; int b; };
struct S { int m; T z[0]; };
extern const S b[];
A s(b[2].m);
A *address() { return &s; }

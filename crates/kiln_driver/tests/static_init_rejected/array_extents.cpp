// The fold outside a constant context fails after a division by zero once it
// constructs an array of class objects, not when the array has no elements.
struct L { int v; constexpr L(int x = 1) : v(x) {} };
struct Z { int a; L z[0]; constexpr Z(int x) : a(x), z() {} };
struct Z2 { int a; L z[2][0]; constexpr Z2(int x) : a(x), z() {} };
struct D { int a; L z[0]; constexpr D(int x) : a(x) {} };
struct D2 { int a; L z[2][0]; constexpr D2(int x) : a(x) {} };
struct O { int a; L z[1]; constexpr O(int x) : a(x) {} };
struct O2 { int a; L z[2][3]; constexpr O2(int x) : a(x) {} };
Z s_z(1. / 0. > 0 ? 1 : 2);
D s_d(1. / 0. > 0 ? 1 : 2);
D2 s_d2(1. / 0. > 0 ? 1 : 2);   // no initializer for the member: clang `CollectFieldInitializer`
Z2 d_z2(1. / 0. > 0 ? 1 : 2);
O d_o(1. / 0. > 0 ? 1 : 2);
O2 d_o2(1. / 0. > 0 ? 1 : 2);
Z c_z(1); Z2 c_z2(1); D c_d(1); D2 c_d2(1); O c_o(1); O2 c_o2(1);

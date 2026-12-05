// [dcl.typedef]/9 (WP-4096): -Wno-non-c-typedef-for-linkage silences the
// warning for both typedef and alias declarations.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ args: -Wno-non-c-typedef-for-linkage
struct B {};
typedef struct { int f() { return 1; } } T1;
using U1 = struct { int f() { return 1; } };
typedef struct : B { int x = 1; } T2;
using U2 = struct : B { int x = 1; };
struct O {
  using UB = struct { int g() { return 1; } };
};

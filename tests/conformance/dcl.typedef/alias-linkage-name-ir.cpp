// [dcl.typedef]/9 (WP-4096): alias-declaration gives linkage name to
// anonymous class/enum in namespace scope, class scope, class templates, and
// local scope; verified against clang's IR.
//@ expect: ir
//@ std: c++20
//@ args: -Wno-non-c-typedef-for-linkage

using UA = struct {
  int f() { return 1; }
};
int call_ua(UA a) { return a.f(); }

using UE = enum { E0 = 1 };
void foo(UE) {}

struct O {
  using UB = struct {
    int g() { return 1; }
  };
  using UBE = enum { B0 = 2 };
};
int call_ub(O::UB b) { return b.g(); }
void bar(O::UBE) {}

template <class T> struct OT {
  using UB = struct {
    T x;
    int g() { return (int)x; }
  };
  using UBE = enum { TE0 = sizeof(T) };
};
int call_ot(OT<int>::UB b) { return b.g(); }
void bar_ot(OT<int>::UBE) {}

// Shared header for two-TU link-and-run test of [dcl.typedef]/9 alias-declaration
// linkage names (WP-4096).
#pragma once

using UA = struct {
  int v;
  int f() { return v + 1; }
};

using UE = enum { E0 = 10, E1 = 20 };

namespace N {
using NA = struct {
  int v;
  int f() { return v + 2; }
};
using NE = enum { NE0 = 5 };
} // namespace N

struct O {
  using UB = struct {
    int v;
    int g() { return v * 2; }
  };
  using UBE = enum { B0 = 3, B1 = 4 };
};

template <class T> struct OT {
  using UB = struct {
    T v;
    int g() { return (int)v + 5; }
  };
  using UBE = enum { TE0 = sizeof(T) };
};

int tu2_ua(UA a);
int tu2_ue(UE e);
int tu2_na(N::NA a);
int tu2_ne(N::NE e);
int tu2_ub(O::UB b);
int tu2_ube(O::UBE e);
int tu2_ot(OT<int>::UB b);
int tu2_ote(OT<int>::UBE e);

// [dcl.typedef]/9 (WP-4096): an alias-declaration directly naming an
// unqualified anonymous class or enumeration confers its name for linkage
// purposes in namespace scope, nested/anonymous namespace scope, class scope,
// class templates, and local scope. Non-direct aliases (pointer, cv-qualified,
// array, already-named, second alias) must not confer a linkage name.
//@ args: -Wno-non-c-typedef-for-linkage

using UA = struct {
  int f() { return 1; }
};
int call_ua(UA a) { return a.f(); }

using UE = enum { E0 = 1 };
void foo(UE) {}

namespace N {
using UA = struct {
  int f() { return 2; }
};
using UE = enum { NE0 = 2 };
} // namespace N
int call_n(N::UA a) { return a.f(); }
void foo_n(N::UE) {}

namespace {
using AnonNS = struct {
  int f() { return 3; }
};
} // namespace
int call_anon() {
  AnonNS a;
  return a.f();
}

struct O {
  using UB = struct {
    int g() { return 4; }
  };
  using UBE = enum { B0 = 4 };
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

inline int inl() {
  struct {
    int a;
    int f() { return a; }
  } s0{1};
  using UL = struct {
    int g() { return 2; }
  };
  typedef struct {
    int h() { return 3; }
  } TL;
  UL u;
  TL t;
  return s0.f() + u.g() + t.h();
}
int call_inl() { return inl(); }

// Non-direct aliases must NOT confer linkage names.
using P = struct {
  int x;
  int f() { return x; }
} *;
using C = const struct {
  int x;
  int f() const { return x; }
};
using A = struct {
  int x;
  int f() { return x; }
}[2];
using NA = struct Named {
  int f() { return 1; }
};
using U1 = struct {
  int f() { return 5; }
};
using U2 = U1;
int call_nondirect() {
  P p = nullptr;
  C c{1};
  A a{{1}, {2}};
  NA n;
  U2 u;
  return (p ? p->f() : 0) + c.f() + a[0].f() + n.f() + u.f();
}

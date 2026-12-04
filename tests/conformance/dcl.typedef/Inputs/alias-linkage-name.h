#pragma once

// Namespace-scope alias-named unnamed class, enum, fixed enum, union, and
// second alias ([dcl.typedef]/9, WP-4237).
using L = struct {
  int x;
  int g();
  static int s();
};
using L2 = L;

using E = enum { k_A = 1, k_B = 2 };
using EF = enum : int { k_F = 3 };
using U = union {
  int i;
  float f;
};

int take_l2(L2);
int take_e(E);
int take_ef(EF);
int take_u(U);

// Class-scope alias-named unnamed class.
struct Outer {
  using M = struct {
    int y;
    int g();
  };
};

// Class-template and nested class-template alias-named unnamed tags.
template <bool B> struct S {
  using Direction = enum { k_Forward = 1, k_Backward = 2 };
  using Rec = struct {
    int v;
  };
  using Un = union {
    int i;
    float f;
  };
  static int f(Direction);
  static int g(Rec *, Un *);
  template <int N> struct In {
    using IE = enum { i_A = 5 };
    using IR = struct {
      int w;
    };
    static int h(IE, IR *);
  };
};

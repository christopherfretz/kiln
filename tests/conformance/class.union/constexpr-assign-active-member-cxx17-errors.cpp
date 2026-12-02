// [expr.const]/2 (C++17, pre-P1330R0): changing the active member of a union
// by assignment during constant evaluation is ill-formed in C++17 (P1330R0
// allowed it starting in C++20). WP-3976.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ args: -Wno-invalid-constexpr -Wno-c++20-extensions
//@ diag: 58:15 error "static assertion expression is not an integral constant expression"
//@ diag: 55:7 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 58:15 note "in call to 'simple_change()'"
//@ diag: 70:15 error "static assertion expression is not an integral constant expression"
//@ diag: 67:24 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 70:15 note "in call to 'array_index_side_effect()'"
//@ diag: 86:15 error "static assertion expression is not an integral constant expression"
//@ diag: 83:9 note "assignment to member 'y' of union with active member 'x' is not allowed in a constant expression"
//@ diag: 86:15 note "in call to 'nested_inner_change()'"
//@ diag: 93:15 error "static assertion expression is not an integral constant expression"
//@ diag: 90:7 note "assignment to member 'z' of union with active member 'i' is not allowed in a constant expression"
//@ diag: 93:15 note "in call to 'nested_outer_change()'"
//@ diag: 107:15 error "static assertion expression is not an integral constant expression"
//@ diag: 104:7 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 107:15 note "in call to 'struct_anon_union()'"
//@ diag: 117:15 error "static assertion expression is not an integral constant expression"
//@ diag: 114:5 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 117:15 note "in call to 'local_anon_union()'"
//@ diag: 133:15 error "static assertion expression is not an integral constant expression"
//@ diag: 130:9 note "assignment to member 's' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 133:15 note "in call to 'union_struct_field()'"
//@ diag: 140:15 error "static assertion expression is not an integral constant expression"
//@ diag: 137:7 note "member call on member 's' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 140:15 note "in call to 'union_struct_whole()'"
//@ diag: 153:15 error "static assertion expression is not an integral constant expression"
//@ diag: 150:7 note "member call on member 'e' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 153:15 note "in call to 'union_empty_whole()'"
//@ diag: 161:15 error "static assertion expression is not an integral constant expression"
//@ diag: 158:8 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 161:15 note "in call to 'union_arrow()'"
//@ diag: 174:15 error "static assertion expression is not an integral constant expression"
//@ diag: 171:7 note "assignment to member 'a' of union with no active member is not allowed in a constant expression"
//@ diag: 174:15 note "in call to 'uninit_union_assign()'"
//@ diag: 187:15 error "static assertion expression is not an integral constant expression"
//@ diag: 184:7 note "member call on member 'i' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 187:15 note "in call to 'outer_union_inner_whole()'"
//@ diag: 199:15 error "static assertion expression is not an integral constant expression"
//@ diag: 196:24 note "member call on member 's' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 199:15 note "in call to 'union_struct_array_index_side_effect()'"

union U {
  int a;
  int b;
};

constexpr int simple_change() {
  U u{1};
  u.b = 2;
  return u.b;
}
static_assert(simple_change() == 2, "");

union Arr {
  int a[2];
  int b[2];
};

constexpr int array_index_side_effect() {
  Arr u{{1, 2}};
  u.b[(u.a[0] = 7, 1)] = 5;
  return u.b[1];
}
static_assert(array_index_side_effect() == 5, "");

union Inner {
  int x;
  int y;
};
union Outer {
  Inner i;
  int z;
};

constexpr int nested_inner_change() {
  Outer o{{1}};
  o.i.y = 2;
  return o.i.y;
}
static_assert(nested_inner_change() == 2, "");

constexpr int nested_outer_change() {
  Outer o{{1}};
  o.z = 2;
  return o.z;
}
static_assert(nested_outer_change() == 2, "");

struct WithAnon {
  union {
    int a;
    int b;
  };
};

constexpr int struct_anon_union() {
  WithAnon s{1};
  s.b = 2;
  return s.b;
}
static_assert(struct_anon_union() == 2, "");

constexpr int local_anon_union() {
  union {
    int a = 1;
    int b;
  };
  b = 2;
  return b;
}
static_assert(local_anon_union() == 2, "");

struct Pair {
  int x;
  int y;
};
union WithStruct {
  int a;
  Pair s;
};

constexpr int union_struct_field() {
  WithStruct u{1};
  u.s.x = 2;
  return u.s.x;
}
static_assert(union_struct_field() == 2, "");

constexpr int union_struct_whole() {
  WithStruct u{1};
  u.s = Pair{2, 3};
  return u.s.x;
}
static_assert(union_struct_whole() == 2, "");

struct Empty {};
union WithEmpty {
  int a;
  Empty e;
};

constexpr int union_empty_whole() {
  WithEmpty u{1};
  u.e = Empty{};
  return 0;
}
static_assert(union_empty_whole() == 0, "");

constexpr int union_arrow() {
  U u{1};
  U* p = &u;
  p->b = 2;
  return u.b;
}
static_assert(union_arrow() == 2, "");

union Uninit {
  int a;
  int b;
  constexpr Uninit() {}
};

constexpr int uninit_union_assign() {
  Uninit u;
  u.a = 1;
  return u.a;
}
static_assert(uninit_union_assign() == 1, "");

union Outer2 {
  int a;
  Inner i;
};

constexpr int outer_union_inner_whole() {
  Outer2 o{1};
  Inner i2{2};
  o.i = i2;
  return o.i.x;
}
static_assert(outer_union_inner_whole() == 2, "");

union ArrStruct {
  int a[2];
  Pair s[2];
};

constexpr int union_struct_array_index_side_effect() {
  ArrStruct u{{1, 2}};
  u.s[(u.a[0] = 7, 1)] = Pair{5, 6};
  return u.s[1].x;
}
static_assert(union_struct_array_index_side_effect() == 5, "");

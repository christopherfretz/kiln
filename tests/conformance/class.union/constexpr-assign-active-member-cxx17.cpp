// [expr.const]/2 (C++17, pre-P1330R0): assigning to the ALREADY active member
// of a union, or trivially copy/move-assigning a whole union (or a struct
// containing a union), remains valid in C++17 constant evaluation. WP-3976.
//@ std: c++17
//@ expect: compile-ok

union U {
  int a;
  float b;
  constexpr U(int x) : a(x) {}
  constexpr U(float y) : b(y) {}
};

constexpr int same_active_scalar() {
  U u(1);
  u.a = 2;
  return u.a;
}
static_assert(same_active_scalar() == 2, "");

union Arr {
  int a[2];
  int b[2];
};

constexpr int same_active_array() {
  Arr u{{1, 2}};
  u.a[1] = 5;
  return u.a[0] + u.a[1];
}
static_assert(same_active_array() == 6, "");

struct Pair {
  int x;
  int y;
};
union WithStruct {
  int a;
  Pair s;
  constexpr WithStruct(Pair p) : s(p) {}
};

constexpr int same_active_struct() {
  WithStruct u(Pair{1, 2});
  u.s = Pair{3, 4};
  return u.s.x + u.s.y;
}
static_assert(same_active_struct() == 7, "");

constexpr float whole_union_assign() {
  U u1(1);
  U u2(2.5f);
  u1 = u2;
  return u1.b;
}
static_assert(whole_union_assign() == 2.5f, "");

struct Wrap {
  U u;
};

constexpr float struct_wrapping_union_assign() {
  Wrap s1{U(1)};
  Wrap s2{U(3.5f)};
  s1 = s2;
  return s1.u.b;
}
static_assert(struct_wrapping_union_assign() == 3.5f, "");

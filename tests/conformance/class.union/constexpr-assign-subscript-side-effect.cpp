// [class.union.general]/6, [expr.ass]/1: in a constexpr assignment whose LHS
// names a union member through an array subscript (or nested member/subscript
// chain), activating the union member happens at store time, after evaluating
// the RHS and every subscript index expression. Likewise, union active-member
// checks for reads, compound assignments, and increments happen after index
// evaluation. WP-3947.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

union U {
  int a[2];
  int b[2];
};

constexpr int repro_valid() {
  U u{.a = {0, 0}};
  u.b[(u.a[0] = 7, 1)] = 5;
  return u.b[1];
}
static_assert(repro_valid() == 5);

constexpr int read_active_in_index() {
  U u{.a = {1, 0}};
  u.b[u.a[0]] = 5;
  return u.b[1];
}
static_assert(read_active_in_index() == 5);

constexpr int rhs_side_effect() {
  U u{.a = {0, 0}};
  u.b[0] = (u.a[0] = 7, 5);
  return u.b[0];
}
static_assert(rhs_side_effect() == 5);

constexpr int reversed_subscript() {
  U u{.a = {1, 0}};
  (u.a[0])[u.b] = 5;
  return u.b[1];
}
static_assert(reversed_subscript() == 5);

constexpr int arrow_subscript() {
  U u{.a = {0, 0}};
  U *p = &u;
  p->b[(p->a[0] = 7, 1)] = 5;
  return p->b[1];
}
static_assert(arrow_subscript() == 5);

constexpr int deref_subscript() {
  U u{.a = {0, 0}};
  U *p = &u;
  (*p).b[(p->a[0] = 7, 1)] = 5;
  return u.b[1];
}
static_assert(deref_subscript() == 5);

union Inner {
  int a[2];
  int b[2];
};
union Outer {
  Inner u1;
  Inner u2;
};

constexpr int nested_unions() {
  Outer o{.u1 = {.a = {1, 2}}};
  o.u2.b[(o.u1.a[0] = 3, 1)] = 9;
  return o.u2.b[1];
}
static_assert(nested_unions() == 9);

struct WithAnon {
  union {
    int a[2];
    int b[2];
  };
};

constexpr int anon_union() {
  WithAnon s{.a = {0, 0}};
  s.b[(s.a[0] = 7, 1)] = 5;
  return s.b[1];
}
static_assert(anon_union() == 5);

constexpr int array_of_unions() {
  U arr[2]{{.a = {0, 0}}, {.a = {0, 0}}};
  arr[(arr[0].a[0] = 7, 0)].b[1] = 5;
  return arr[0].b[1];
}
static_assert(array_of_unions() == 5);

struct ArrWrap {
  int x[2];
};
union StructInUnion {
  int a;
  ArrWrap s;
};

constexpr int struct_arr_in_union() {
  StructInUnion u{.a = 1};
  u.s.x[(u.a = 7, 1)] = 5;
  return u.s.x[1];
}
static_assert(struct_arr_in_union() == 5);

struct InnerArr {
  int y[2];
};
union MultiLevel {
  int a;
  InnerArr t[2];
};

constexpr int multi_level_subscripts() {
  MultiLevel u{.a = 1};
  u.t[(u.a = 2, 1)].y[(u.a = 3, 1)] = 9;
  return u.t[1].y[1];
}
static_assert(multi_level_subscripts() == 9);

union Matrix {
  int a[2][2];
  int b[2][2];
};

constexpr int multidim_subscripts() {
  Matrix u{.a = {{0, 0}, {0, 0}}};
  u.b[(u.a[0][0] = 1, 1)][(u.a[0][1] = 2, 1)] = 5;
  return u.b[1][1];
}
static_assert(multidim_subscripts() == 5);

struct TrivialS {
  int x;
};
union TrivialU {
  TrivialS a[2];
  TrivialS b[2];
};

constexpr int trivial_assign_idx() {
  TrivialU u{.a = {{1}, {2}}};
  u.b[(u.a[0] = TrivialS{7}, 1)] = TrivialS{5};
  return u.b[1].x;
}
static_assert(trivial_assign_idx() == 5);

constexpr int trivial_assign_rhs() {
  TrivialU u{.a = {{1}, {2}}};
  u.b[0] = (u.a[0] = TrivialS{7}, TrivialS{5});
  return u.b[0].x;
}
static_assert(trivial_assign_rhs() == 5);

constexpr int compound_idx_activates() {
  U u{.a = {1, 2}};
  u.b[(u.b[0] = 3, 0)] += 5;
  return u.b[0];
}
static_assert(compound_idx_activates() == 8);

constexpr int preinc_idx_activates() {
  U u{.a = {1, 2}};
  return ++u.b[(u.b[0] = 3, 0)];
}
static_assert(preinc_idx_activates() == 4);

constexpr int postinc_idx_activates() {
  U u{.a = {1, 2}};
  int r = u.b[(u.b[0] = 3, 0)]++;
  return r * 10 + u.b[0];
}
static_assert(postinc_idx_activates() == 34);

constexpr int read_idx_activates() {
  U u{.a = {1, 2}};
  return u.b[(u.b[0] = 9, 0)];
}
static_assert(read_idx_activates() == 9);

constexpr int chained_assign() {
  U u{.a = {0, 0}};
  u.b[0] = u.a[0] = 5;
  return u.b[0];
}
static_assert(chained_assign() == 5);

constexpr int comma_base() {
  U u{.a = {0, 0}};
  (u.a[0] = 7, u).b[1] = 5;
  return u.b[1];
}
static_assert(comma_base() == 5);

constexpr int ternary_base(bool c) {
  U u{.a = {0, 0}}, u2{.a = {0, 0}};
  (c ? u : u2).b[1] = 5;
  return u.b[1];
}
static_assert(ternary_base(true) == 5);

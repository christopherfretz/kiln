// Trivial copy/move assignment operator in C++14 evaluates RHS before LHS in
// constant evaluation (matching clang 19 and clang 22), while explicit
// `.operator=(...)` evaluates LHS before RHS. WP-3976.
//@ std: c++14
//@ args: -Wno-unsequenced
//@ expect: compile-ok

struct S {
  int v;
};

constexpr int trivial_copy_rhs_first() {
  S a[2] = {{0}, {0}};
  int i = 0;
  a[i] = (i = 1, S{5});
  return a[0].v * 10 + a[1].v;
}
static_assert(trivial_copy_rhs_first() == 5, "");

constexpr int trivial_explicit_lhs_first() {
  S a[2] = {{0}, {0}};
  int i = 0;
  a[i].operator=((i = 1, S{5}));
  return a[0].v * 10 + a[1].v;
}
static_assert(trivial_explicit_lhs_first() == 50, "");

union U {
  int v;
  float f;
};

constexpr int trivial_union_rhs_first() {
  U a[2] = {{0}, {0}};
  int i = 0;
  a[i] = (i = 1, U{7});
  return a[0].v * 10 + a[1].v;
}
static_assert(trivial_union_rhs_first() == 7, "");

struct User {
  int v;
  constexpr User& operator=(const User& o) {
    v = o.v;
    return *this;
  }
};

constexpr int user_assign_rhs_first() {
  User a[2] = {{0}, {0}};
  int i = 0;
  a[i] = User{(i = 1, 9)};
  return a[0].v * 10 + a[1].v;
}
static_assert(user_assign_rhs_first() == 9, "");

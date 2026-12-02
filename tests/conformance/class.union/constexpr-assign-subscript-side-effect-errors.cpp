// [class.union.general]/6: activating a union member on assignment happens at
// store time (after index evaluation), so reading the previously active member
// afterwards is ill-formed; compound assignment, increment, and reads check the
// active member after index evaluation; parenthesized, comma, and conditional
// LHS expressions are not in S(E) and do not change the active member. WP-3947.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 47:15 error "static assertion expression is not an integral constant expression"
//@ diag: 45:10 note "read of member 'a' of union with active member 'b' is not allowed in a constant expression"
//@ diag: 47:15 note "in call to 'read_old_after_store(true)'"
//@ diag: 57:15 error "static assertion expression is not an integral constant expression"
//@ diag: 55:10 note "read of member 'u1' of union with active member 'u2' is not allowed in a constant expression"
//@ diag: 57:15 note "in call to 'nested_read_old(true)'"
//@ diag: 64:15 error "static assertion expression is not an integral constant expression"
//@ diag: 61:31 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 64:15 note "in call to 'compound_deactivated(true)'"
//@ diag: 70:15 error "static assertion expression is not an integral constant expression"
//@ diag: 68:14 note "increment of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 70:15 note "in call to 'preinc_deactivated(true)'"
//@ diag: 76:15 error "static assertion expression is not an integral constant expression"
//@ diag: 74:34 note "increment of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 76:15 note "in call to 'postinc_deactivated(true)'"
//@ diag: 82:15 error "static assertion expression is not an integral constant expression"
//@ diag: 80:14 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 82:15 note "in call to 'read_deactivated(true)'"
//@ diag: 89:15 error "static assertion expression is not an integral constant expression"
//@ diag: 86:31 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 89:15 note "in call to 'comma_lhs(true)'"
//@ diag: 96:15 error "static assertion expression is not an integral constant expression"
//@ diag: 93:33 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 96:15 note "in call to 'paren_lhs(true)'"
//@ diag: 103:15 error "static assertion expression is not an integral constant expression"
//@ diag: 100:30 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 103:15 note "in call to 'ternary_lhs(true)'"

union U {
  int a[2];
  int b[2];
};

constexpr int read_old_after_store(bool c) {
  U u{.a = {0, 0}};
  if (c) u.b[(u.a[0] = 7, 1)] = 5;
  return u.a[0];
}
static_assert(read_old_after_store(true) == 7);

union Inner { int a[2]; int b[2]; };
union Outer { Inner u1; Inner u2; };

constexpr int nested_read_old(bool c) {
  Outer o{.u1 = {.a = {1, 2}}};
  if (c) o.u2.b[(o.u1.a[0] = 3, 1)] = 9;
  return o.u1.a[0];
}
static_assert(nested_read_old(true) == 3);

constexpr int compound_deactivated(bool c) {
  U u{.b = {1, 2}};
  if (c) u.b[(u.a[0] = 3, 0)] += 5;
  return u.b[0];
}
static_assert(compound_deactivated(true) == 6);

constexpr int preinc_deactivated(bool c) {
  U u{.b = {1, 2}};
  return c ? ++u.b[(u.a[0] = 3, 0)] : 0;
}
static_assert(preinc_deactivated(true) == 2);

constexpr int postinc_deactivated(bool c) {
  U u{.b = {1, 2}};
  return c ? u.b[(u.a[0] = 3, 0)]++ : 0;
}
static_assert(postinc_deactivated(true) == 1);

constexpr int read_deactivated(bool c) {
  U u{.b = {1, 2}};
  return c ? u.b[(u.a[0] = 9, 0)] : 0;
}
static_assert(read_deactivated(true) == 1);

constexpr int comma_lhs(bool c) {
  U u{.a = {0, 0}};
  if (c) (u.a[0] = 7, u.b)[0] = 5;
  return u.b[0];
}
static_assert(comma_lhs(true) == 5);

constexpr int paren_lhs(bool c) {
  U u{.a = {0, 0}};
  if (c) (u.b)[(u.a[0] = 7, 1)] = 5;
  return u.b[1];
}
static_assert(paren_lhs(true) == 5);

constexpr int ternary_lhs(bool c) {
  U u{.a = {1, 0}};
  (c ? u.b[u.a[0]] : u.a[0]) = 5;
  return u.b[1];
}
static_assert(ternary_lhs(true) == 5);

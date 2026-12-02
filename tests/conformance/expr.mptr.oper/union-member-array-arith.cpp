// [expr.mptr.oper]/6, [expr.add]/4-5, [class.union.general]: `u.*pm`
// designates the union member `pm` names, so pointer arithmetic on it
// (a subscript, `+`, a difference) steps within that member's array, not
// within a sibling array member over the same bytes (WP-3903). Directly,
// through an anonymous union, through a base class and through nested
// unions.
//@ expect: compile-ok
//@ std: c++20
union U { int a[1]; int b[4]; };
constexpr int (U::*pm)[4] = &U::b;

constexpr int store() {
  U u{.b = {}};
  (u.*pm)[2] = 5;
  return u.b[2];
}
static_assert(store() == 5);

constexpr long diff() {
  U u{.b = {}};
  return (u.*pm) + 1 - u.b;
}
static_assert(diff() == 1);

constexpr int read_end() {
  U u{.b = {1, 2, 3, 4}};
  int *p = u.*pm;
  return *(p + 3) + (u.*pm)[1];
}
static_assert(read_end() == 6);

// A member of an anonymous union, reached through a base class.
struct S { int h; union { int a[1]; int b[4]; }; };
struct B0 { int pad; };
struct D : B0, S {};
constexpr int (D::*dpm)[4] = &S::b;
constexpr int via_base() {
  D d{};
  d.b[0] = 0;
  (d.*dpm)[3] = 9;
  return d.b[3] + int((d.*dpm) + 4 - d.b);
}
static_assert(via_base() == 13);

// Nested unions: each `.*` names its member.
union Inner { int a[1]; int b[3]; };
union Outer { int c[2]; Inner i; };
constexpr Inner Outer::*opm = &Outer::i;
constexpr int (Inner::*ipm)[3] = &Inner::b;
constexpr int nested() {
  Outer o{.i = {.b = {}}};
  ((o.*opm).*ipm)[2] = 4;
  return o.i.b[2] + int(((o.*opm).*ipm) + 3 - o.i.b);
}
static_assert(nested() == 7);

// A member of a struct member reached through `.*`.
struct In { int b[3]; };
union U3 { int a[1]; In s; };
constexpr In U3::*spm = &U3::s;
constexpr int member_of() {
  U3 u{.s = {}};
  (u.*spm).b[2] = 8;
  return u.s.b[2];
}
static_assert(member_of() == 8);

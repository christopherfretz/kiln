// [expr.mptr.oper]/6, [expr.add]/4: `(u.*pm)[i]` steps within the member
// `pm` names; an index past its end is out of bounds, though a sibling
// array member covers the bytes (WP-3903).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 18:15 error "static assertion expression is not an integral constant expression"
//@ diag: 14:3 note "cannot refer to element 3 of array of 2 elements in a constant expression"
//@ diag: 18:15 note "in call to 'past(3)'"
union U { int a[8]; int b[2]; };
constexpr int (U::*pm)[2] = &U::b;
constexpr int past(int i) {
  U u{.b = {}};
  (u.*pm)[i] = 1;
  return u.b[0];
}
static_assert(past(1) == 0);
static_assert(past(3) == 0);

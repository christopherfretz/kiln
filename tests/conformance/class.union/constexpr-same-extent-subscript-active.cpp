// [class.union.general], [expr.const]/10.9, [expr.add]/4: a subscript
// of a union array member whose sibling has the same extent takes the
// untagged path (WP-3904), and still checks the active member and the
// member's own bounds.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:15 error "static assertion expression is not an integral constant expression"
//@ diag: 14:57 note "read of member 'a' of union with active member 'b' is not allowed in a constant expression"
//@ diag: 15:15 note "in call to 'r(1)'"
//@ diag: 17:15 error "static assertion expression is not an integral constant expression"
//@ diag: 16:57 note "assignment to member 'a' of union with active member 'b' is not allowed in a constant expression"
//@ diag: 17:15 note "in call to 'w(1)'"
union U { int a[4]; int b[4]; };
constexpr int r(int i) { U u{.b = {1, 2, 3, 4}}; return u.a[i]; }
static_assert(r(1) == 2);
constexpr int w(int i) { U u{.b = {1, 2, 3, 4}}; u.a[i] += 1; return u.a[i]; }
static_assert(w(1) == 3);
constexpr int ok(int i) { U u{.b = {1, 2, 3, 4}}; u.b[i] += 5; return u.b[i] + u.b[3]; }
static_assert(ok(2) == 12);

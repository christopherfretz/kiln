// [class.union.general]/2, [expr.const]/10.9, [expr.add]/5: the result of
// an assignment, compound assignment or prefix increment of a union array
// element is that element's lvalue, which still designates the member it
// was formed through after a sibling member becomes active. Reading or
// writing through it, or subtracting it from a pointer into the sibling,
// is not a constant expression. A discarded-value write needs no such
// lvalue (WP-3904).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 45:15 error "static assertion expression is not an integral constant expression"
//@ diag: 44:90 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 45:15 note "in call to 'inc(1)'"
//@ diag: 47:15 error "static assertion expression is not an integral constant expression"
//@ diag: 46:95 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 47:15 note "in call to 'add(1)'"
//@ diag: 49:15 error "static assertion expression is not an integral constant expression"
//@ diag: 48:91 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 49:15 note "in call to 'dec(1)'"
//@ diag: 51:15 error "static assertion expression is not an integral constant expression"
//@ diag: 50:97 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 51:15 note "in call to 'shl(1)'"
//@ diag: 53:15 error "static assertion expression is not an integral constant expression"
//@ diag: 52:84 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 53:15 note "in call to 'wr(1)'"
//@ diag: 55:15 error "static assertion expression is not an integral constant expression"
//@ diag: 54:97 note "read of member 't' of union with active member 's' is not allowed in a constant expression"
//@ diag: 55:15 note "in call to 'nest(1)'"
//@ diag: 57:15 error "static assertion expression is not an integral constant expression"
//@ diag: 56:99 note "subtracted pointers are not elements of the same array"
//@ diag: 57:15 note "in call to 'sub1(1)'"
//@ diag: 59:15 error "static assertion expression is not an integral constant expression"
//@ diag: 58:105 note "subtracted pointers are not elements of the same array"
//@ diag: 59:15 note "in call to 'sub2(1)'"
//@ diag: 61:15 error "static assertion expression is not an integral constant expression"
//@ diag: 60:107 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 61:15 note "in call to 'mem(1)'"
//@ diag: 63:15 error "static assertion expression is not an integral constant expression"
//@ diag: 62:106 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 63:15 note "in call to 'cls(1)'"
union U { int a[4]; int b[4]; };
struct E { int e; };
union V { E a[4]; E b[4]; };
union O { struct { int a[4]; } s; struct { int b[4]; } t; };
constexpr int inc(int i) { U u{.b = {1, 2, 3, 4}}; int &r = ++u.b[i]; u.a[i] = 9; return r; }
static_assert(inc(1) == 9);
constexpr int add(int i) { U u{.b = {1, 2, 3, 4}}; int &r = (u.b[i] += 1); u.a[i] = 9; return r; }
static_assert(add(1) == 9);
constexpr int dec(int i) { U u{.b = {1, 2, 3, 4}}; int *p = &--u.b[i]; u.a[i] = 9; return *p; }
static_assert(dec(1) == 9);
constexpr int shl(int i) { U u{.b = {1, 2, 3, 4}}; int *p = &(u.b[i] <<= 1); u.a[i] = 9; return *p; }
static_assert(shl(1) == 9);
constexpr int wr(int i) { U u{.b = {1, 2, 3, 4}}; int &r = ++u.b[i]; u.a[i] = 9; r = 3; return u.a[i]; }
static_assert(wr(1) == 3);
constexpr int nest(int i) { O o{.t = {{1, 2, 3, 4}}}; int &r = ++o.t.b[i]; o.s.a[i] = 9; return r; }
static_assert(nest(1) == 9);
constexpr long sub1(int i) { U u{.b = {1, 2, 3, 4}}; int *p = &(u.b[i] = 7); u.a[0] = 1; return p - &u.a[0]; }
static_assert(sub1(1) == 1);
constexpr long sub2(int i) { U u{.b = {1, 2, 3, 4}}; int *p = &(u.b[i] = 7); u.a[0] = 1; return &u.a[0] - p; }
static_assert(sub2(1) == -1);
constexpr int mem(int i) { V v{.b = {{1}, {2}, {3}, {4}}}; int &r = (v.b[i].e = 5); v.a[i] = E{9}; return r; }
static_assert(mem(1) == 9);
constexpr int cls(int i) { V v{.b = {{1}, {2}, {3}, {4}}}; E &r = (v.b[i] = E{5}); v.a[i] = E{9}; return r.e; }
static_assert(cls(1) == 9);
constexpr int ok(int i) {
  U u{.b = {1, 2, 3, 4}};
  u.b[i] = 5; u.b[i] += 1; ++u.b[i]; u.b[i]--; (u.b[i]) <<= 1;
  O o{.t = {{1, 2, 3, 4}}};
  ++o.t.b[i];
  int *p = &++u.b[i];
  return *p + int(p - u.b) + o.t.b[i];
}
static_assert(ok(1) == 13 + 1 + 3);

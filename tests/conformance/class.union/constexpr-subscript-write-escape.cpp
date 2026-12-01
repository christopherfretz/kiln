// [class.union.general]/2, [expr.const]/10.9, [expr.add]/5: the result of
// an assignment, compound assignment or prefix increment of a union array
// element, or of a member of one (directly, through a base class or
// through `.*`), is an lvalue that still designates the union member it
// was formed through after a sibling member becomes active. Reading or
// writing through it, or subtracting it from a pointer into the sibling,
// is not a constant expression. A discarded-value write needs no such
// lvalue (WP-3904).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 68:15 error "static assertion expression is not an integral constant expression"
//@ diag: 67:90 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 68:15 note "in call to 'inc(1)'"
//@ diag: 70:15 error "static assertion expression is not an integral constant expression"
//@ diag: 69:95 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 70:15 note "in call to 'add(1)'"
//@ diag: 72:15 error "static assertion expression is not an integral constant expression"
//@ diag: 71:91 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 72:15 note "in call to 'dec(1)'"
//@ diag: 74:15 error "static assertion expression is not an integral constant expression"
//@ diag: 73:97 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 74:15 note "in call to 'shl(1)'"
//@ diag: 76:15 error "static assertion expression is not an integral constant expression"
//@ diag: 75:84 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 76:15 note "in call to 'wr(1)'"
//@ diag: 78:15 error "static assertion expression is not an integral constant expression"
//@ diag: 77:97 note "read of member 't' of union with active member 's' is not allowed in a constant expression"
//@ diag: 78:15 note "in call to 'nest(1)'"
//@ diag: 80:15 error "static assertion expression is not an integral constant expression"
//@ diag: 79:99 note "subtracted pointers are not elements of the same array"
//@ diag: 80:15 note "in call to 'sub1(1)'"
//@ diag: 82:15 error "static assertion expression is not an integral constant expression"
//@ diag: 81:105 note "subtracted pointers are not elements of the same array"
//@ diag: 82:15 note "in call to 'sub2(1)'"
//@ diag: 84:15 error "static assertion expression is not an integral constant expression"
//@ diag: 83:107 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 84:15 note "in call to 'mem(1)'"
//@ diag: 86:15 error "static assertion expression is not an integral constant expression"
//@ diag: 85:106 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 86:15 note "in call to 'cls(1)'"
//@ diag: 88:15 error "static assertion expression is not an integral constant expression"
//@ diag: 87:109 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 88:15 note "in call to 'madd(1)'"
//@ diag: 90:15 error "static assertion expression is not an integral constant expression"
//@ diag: 89:104 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 90:15 note "in call to 'minc(1)'"
//@ diag: 92:15 error "static assertion expression is not an integral constant expression"
//@ diag: 91:131 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 92:15 note "in call to 'mptr(1)'"
//@ diag: 94:15 error "static assertion expression is not an integral constant expression"
//@ diag: 93:86 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 94:15 note "in call to 'base(1)'"
//@ diag: 96:15 error "static assertion expression is not an integral constant expression"
//@ diag: 95:103 note "assignment to member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 96:15 note "in call to 'mwr(1)'"
//@ diag: 98:15 error "static assertion expression is not an integral constant expression"
//@ diag: 97:86 note "read of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 98:15 note "in call to 'row(1)'"
union U { int a[4]; int b[4]; };
struct E { int e; };
union V { E a[4]; E b[4]; };
union O { struct { int a[4]; } s; struct { int b[4]; } t; };
struct Bx { int k; };
struct Dx : Bx { int z; };
union W { Dx a[4]; Dx b[4]; };
union M { int a[2][4]; int b[2][4]; };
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
constexpr int madd(int i) { V v{.b = {{1}, {2}, {3}, {4}}}; int &r = (v.b[i].e += 1); v.a[i] = E{9}; return r; }
static_assert(madd(1) == 9);
constexpr int minc(int i) { V v{.b = {{1}, {2}, {3}, {4}}}; int &r = ++v.b[i].e; v.a[i] = E{9}; return r; }
static_assert(minc(1) == 9);
constexpr int mptr(int i) { V v{.b = {{1}, {2}, {3}, {4}}}; int E::*pm = &E::e; int &r = (v.b[i].*pm += 1); v.a[i] = E{9}; return r; }
static_assert(mptr(1) == 9);
constexpr int base(int i) { W w{.b = {}}; int &r = ++w.b[i].k; w.a[i] = Dx{}; return r; }
static_assert(base(1) == 0);
constexpr int mwr(int i) { V v{.b = {{1}, {2}, {3}, {4}}}; int &r = (v.b[i].e += 1); v.a[i] = E{9}; r = 3; return v.a[i].e; }
static_assert(mwr(1) == 3);
constexpr int row(int i) { M m{.b = {}}; int &r = ++m.b[1][i]; m.a[1][i] = 9; return r; }
static_assert(row(1) == 9);
constexpr int ok(int i) {
  U u{.b = {1, 2, 3, 4}};
  u.b[i] = 5; u.b[i] += 1; ++u.b[i]; u.b[i]--; (u.b[i]) <<= 1;
  O o{.t = {{1, 2, 3, 4}}};
  ++o.t.b[i];
  int *p = &++u.b[i];
  V v{.b = {{1}, {2}, {3}, {4}}};
  int E::*pm = &E::e;
  v.b[i].e += 1; ++v.b[i].e; v.b[i].*pm = v.b[i].e + 1;
  W w{.b = {}};
  ++w.b[i].k;
  M m{.b = {}};
  m.b[1][i] = 4; ++m.b[1][i];
  return *p + int(p - u.b) + o.t.b[i] + v.b[i].e + w.b[i].k + m.b[1][i];
}
static_assert(ok(1) == 13 + 1 + 3 + 5 + 1 + 5);

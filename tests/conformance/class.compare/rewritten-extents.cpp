// [over.match.oper]/3.4: rewritten and reversed comparisons across every
// semantic shape (<, >, <=, >=, reversed 0 < a, reversed b < a, reversed
// b <=> a, builtin-int <=>, !=, reversed !=, reversed ==, Zero-tag conversion
// on synthesized 0, member <=>, non-trivial return type, conversion to int).
// Checked by `cargo xtask extents` against clang (spec/ast.md §21.2, WP-3769).
//@ expect: compile-ok
//@ std: c++20

struct R { int r; };
struct X { int i; };
struct Y { int j; };
bool operator<(R, int);
bool operator>(R, int);
bool operator<=(R, int);
bool operator>=(R, int);
bool operator<(int, R);
bool operator>(int, R);
bool operator<=(int, R);
bool operator>=(int, R);
R operator<=>(int, R);
R operator<=>(X, X);
R operator<=>(X, Y);
R operator<=>(X, int);

struct Z { int k; };
int operator<=>(Z, Z);
int operator<=>(Z, Y);

struct E { int v; };
bool operator==(E, E);
bool operator==(E, Y);

struct Zero { consteval Zero(int) {} };
struct S { int s; };
bool operator<(S, Zero);
bool operator<(Zero, S);
S operator<=>(S, S);
S operator<=>(S, Y);

struct M {
  int v;
  R operator<=>(const M&) const;
  bool operator==(const M&) const;
};

struct ConvR {
  int r;
  operator int() const;
};
struct C { int v; };
ConvR operator<=>(C, C);

struct D {
  int r;
  ~D();
};
bool operator<(const D&, int);
bool operator<(int, const D&);
struct DT { int v; };
D operator<=>(DT, DT);
D operator<=>(DT, Y);

bool f_lt(X a, X b) { return a < b; }
bool f_gt(X a, X b) { return a > b; }
bool f_le(X a, X b) { return a <= b; }
bool f_ge(X a, X b) { return a >= b; }
bool f_rev_lt_lit(X a) { return 0 < a; }
bool f_rev_lt_xy(Y b, X a) { return b < a; }
R f_rev_sp_xy(Y b, X a) { return b <=> a; }
bool f_builtin_lt(Z a, Z b) { return a < b; }
bool f_builtin_rev_lt(Y b, Z a) { return b < a; }
bool f_ne(E a, E b) { return a != b; }
bool f_rev_ne(Y b, E a) { return b != a; }
bool f_rev_eq(Y b, E a) { return b == a; }
bool f_zero_tag(S a, S b) { return a < b; }
bool f_rev_zero_tag(Y b, S a) { return b < a; }
bool f_member(M a, M b) { return (a < b) && (a != b); }
bool f_conv_r(C a, C b) { return a < b; }
bool f_dt(DT a, DT b, Y y) { return (a < b) && (y < a); }

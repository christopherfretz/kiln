// [class.temporary]/6, [expr.const]: a temporary bound to a reference
// element of an aggregate initialized from a parenthesized expression-list
// dies with the full-expression during constant evaluation too: reading it
// later is an error, and a constexpr variable cannot refer to it. The
// first four were accepted. The braced form and a use in the same
// full-expression stay constant.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-dangling
//@ strict-diags
//@ diag: 35:15 error "constexpr variable 'a' must be initialized by a constant expression"
//@ diag: 33:10 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 35:19 note "in call to 'later()'"
//@ diag: 36:15 error "constexpr variable 'b' must be initialized by a constant expression"
//@ diag: 36:15 note "reference to temporary is not a constant expression"
//@ diag: 36:17 note "temporary created here"
//@ diag: 37:15 error "constexpr variable 'c' must be initialized by a constant expression"
//@ diag: 37:15 note "reference to temporary is not a constant expression"
//@ diag: 37:23 note "temporary created here"
//@ diag: 38:14 error "constexpr variable 'd' must be initialized by a constant expression"
//@ diag: 38:14 note "reference to temporary is not a constant expression"
//@ diag: 38:20 note "temporary created here"
struct Q {
  int v;
  constexpr Q(int v) : v(v) {}
  constexpr ~Q() { v = -1; }
};
struct Agg { const Q &r; };
struct Int { const int &r; };
struct In { Int a; int k; };
constexpr int later() {
  Agg x(Q(3));
  return x.r.v;
}
constexpr int a = later();
constexpr Int b(3);
constexpr Int c = Int(3);
constexpr In d{Int(3), 1};
constexpr int same() { return Agg(Q(3)).r.v; }
static_assert(same() == 3);
constexpr int braced() {
  Agg x{Q(3)};
  return x.r.v;
}
static_assert(braced() == 3);
constexpr Int e{3};
static_assert(e.r == 3);

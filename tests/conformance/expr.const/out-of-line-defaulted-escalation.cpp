// [expr.const]/18.2, /20: a special member or constexpr comparison operator
// defaulted after its first declaration in a non-template class promotes to
// an immediate function when its body contains an immediate-escalating
// expression, so a later non-constant call is ill-formed (WP-4977).
//@ expect: compile-fail
//@ std: c++23
//@ skip(clang): clang records escalation only on the defining redeclaration and accepts later non-constant calls
//@ strict-diags
//@ diag: 44:3 error "call to immediate function 'A::A' is not a constant expression"
//@ diag: 43:4 note "'A' is an immediate constructor because the default initializer of 'x' contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 44:3 note "non-constexpr constructor 'A' cannot be used in a constant expression"
//@ diag: 43:4 note "declared here"
//@ diag: 55:21 error "call to immediate function 'P::P' is not a constant expression"
//@ diag: 54:4 note "'P' is an immediate constructor because the default initializer of 'm' contains a call to an immediate constructor 'M' and that call is not a constant expression"
//@ diag: 55:21 note "non-constexpr constructor 'P' cannot be used in a constant expression"
//@ diag: 54:4 note "declared here"
//@ diag: 63:4 error "call to immediate function 'CA::CA' is not a constant expression"
//@ diag: 62:15 note "'CA' is an immediate constructor because the default initializer of 'x' contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 59:14 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 63:4 note "in call to 'CA()'"
//@ diag: 36:5 note "declared here"
//@ diag: 70:23 error "call to immediate function 'CP::CP' is not a constant expression"
//@ diag: 69:15 note "'CP' is an immediate constructor because the default initializer of 'm' contains a call to an immediate constructor 'M' and that call is not a constant expression"
//@ diag: 48:14 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 69:15 note "in call to 'M()'"
//@ diag: 70:23 note "in call to 'CP()'"
//@ diag: 36:5 note "declared here"
//@ diag: 82:37 error "call to immediate function 'Cmp::operator==' is not a constant expression"
//@ diag: 81:45 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"
//@ diag: 75:57 note "function parameter 'a' with unknown value cannot be used in a constant expression"
//@ diag: 81:45 note "in call to '*this.m.operator==(b.m)'"
//@ diag: 82:37 note "in call to 'a.operator==(b)'"
//@ diag: 82:18 note "declared here"

consteval int sq(int x) { return x * x; }
int g;

// (a) Non-constexpr out-of-line defaulted constructor calling consteval in NSDMI.
struct A {
  int x = sq(g);
  A();
};
A::A() = default;
A a;

// (b) Nested member with immediate constructor.
struct M {
  int v = sq(g);
};
struct P {
  M m;
  P();
};
P::P() = default;
P make_p() { return P(); }

// (c) Same two forms declared constexpr on both declarations.
struct CA {
  int x = sq(g);
  constexpr CA();
};
constexpr CA::CA() = default;
CA ca;

struct CP {
  M m;
  constexpr CP();
};
constexpr CP::CP() = default;
CP make_cp() { return CP(); }

// (d) Constexpr out-of-line defaulted operator==, reading, used after definition.
struct MR {
  int v;
  consteval bool operator==(const MR &o) const { return v == o.v; }
};
struct Cmp {
  MR m;
  constexpr bool operator==(const Cmp &) const;
};
constexpr bool Cmp::operator==(const Cmp &) const = default;
bool use_cmp(Cmp a, Cmp b) { return a == b; }

// C23 7.6.1, [cfenv.syn], [class.compare.default]/4: an implicit `operator==`
// declared for a defaulted `operator<=>` inherits the FP pragma state of that
// `operator<=>`, and an instantiated explicitly defaulted member or friend
// comparison inherits the FP pragma state of its pattern declaration rather
// than the ambient state at the instantiation or use site (WP-5466).
//@ expect: ir
//@ args: -std=c++23 -Wno-unknown-pragmas
#include "../cmp.categories/Inputs/compare.h"

double g = 1.5;

struct NonTriv {
  double v;
  NonTriv() : v(g * 2.0) {}
  NonTriv(const NonTriv& o) : v(o.v + 1.0) {}
  NonTriv& operator=(const NonTriv& o) { v = o.v + 2.0; return *this; }
  ~NonTriv() { g = v; }
  bool operator==(const NonTriv& o) const { return v == o.v; }
};

// Implicit `operator==` (member template, friend template, plain class):
// pattern/class declared outside `FENV_ACCESS ON`.
template <class T> struct C { T x; auto operator<=>(const C&) const = default; };
double k1(double a) {
#pragma STDC FENV_ACCESS ON
  return sizeof(C<double>) + a;
}
bool k2(C<double> a, C<double> b) { return a == b; }
auto k2s(C<double> a, C<double> b) { return a <=> b; }

template <class T> struct E { T x; friend auto operator<=>(const E&, const E&) = default; };
double e1(double a) {
#pragma STDC FENV_ACCESS ON
  return sizeof(E<int>) + a;
}
bool e2(E<int> a, E<int> b) { return a == b; }

template <class T> struct EUsedOn {
  T x;
  friend auto operator<=>(const EUsedOn&, const EUsedOn&) = default;
};
bool e_used_on(EUsedOn<double> a, EUsedOn<double> b) {
#pragma STDC FENV_ACCESS ON
  return a == b;
}

struct P { double x; auto operator<=>(const P&) const = default; };
bool kp(P a, P b) {
#pragma STDC FENV_ACCESS ON
  return a == b;
}

// All explicitly defaulted kinds: pattern outside `FENV_ACCESS ON`, first
// instantiated inside `FENV_ACCESS ON`, used outside -> none are `strictfp`.
template <class T> struct OffAll {
  NonTriv nt;
  T x = g * 3.0;
  OffAll() = default;
  OffAll(const OffAll&) = default;
  OffAll& operator=(const OffAll&) = default;
  ~OffAll() = default;
  bool operator==(const OffAll&) const = default;
};
template <class T> struct OffEqFriend {
  T x;
  friend bool operator==(const OffEqFriend&, const OffEqFriend&) = default;
};
double trig_off(double a) {
#pragma STDC FENV_ACCESS ON
  return sizeof(OffAll<double>) + sizeof(OffEqFriend<double>) + a;
}
void use_off(OffAll<double>& a, OffAll<double>& b, OffEqFriend<double> c, OffEqFriend<double> d) {
  OffAll<double> z;
  OffAll<double> w(a);
  b = w;
  (void)(a == b);
  (void)(c == d);
}

// Pattern outside `FENV_ACCESS ON`, instantiated and used inside
// `FENV_ACCESS ON` -> none are `strictfp`.
template <class T> struct OffUsedOn {
  NonTriv nt;
  T x = g * 3.0;
  OffUsedOn() = default;
  OffUsedOn(const OffUsedOn&) = default;
  OffUsedOn& operator=(const OffUsedOn&) = default;
  ~OffUsedOn() = default;
  bool operator==(const OffUsedOn&) const = default;
};
void use_off_in_fenv(OffUsedOn<double>& a, OffUsedOn<double>& b) {
#pragma STDC FENV_ACCESS ON
  OffUsedOn<double> z;
  OffUsedOn<double> w(a);
  b = w;
  (void)(a == b);
}

// Patterns and plain class declared inside `FENV_ACCESS ON`, instantiated and
// used outside `FENV_ACCESS ON` -> all stay `strictfp`.
#pragma STDC FENV_ACCESS ON
template <class T> struct COn { T x; auto operator<=>(const COn&) const = default; };
template <class T> struct EOn { T x; friend auto operator<=>(const EOn&, const EOn&) = default; };
struct POn { int x; auto operator<=>(const POn&) const = default; };
template <class T> struct OnCtors {
  NonTriv nt;
  T x = g * 3.0;
  OnCtors() = default;
  OnCtors(const OnCtors&) = default;
  ~OnCtors() = default;
};
template <class T> struct OnEqMem {
  T x;
  bool operator==(const OnEqMem&) const = default;
};
template <class T> struct OnEqFriend {
  T x;
  friend bool operator==(const OnEqFriend&, const OnEqFriend&) = default;
};
#pragma STDC FENV_ACCESS OFF

bool use_cmp_on(
    COn<int> a, COn<int> b, EOn<int> c, EOn<int> d, POn e, POn f, OnEqMem<int> m1, OnEqMem<int> m2,
    OnEqFriend<int> f1, OnEqFriend<int> f2) {
  return (a == b) && (c == d) && (e == f) && (m1 == m2) && (f1 == f2);
}
void use_on(OnCtors<double>& a) {
  OnCtors<double> z;
  OnCtors<double> w(a);
}

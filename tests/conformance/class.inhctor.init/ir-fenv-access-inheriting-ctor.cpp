// C23 7.6.1, [cfenv.syn], [class.inhctor.init]/1: an inheriting constructor
// records the FP pragma state at its first declaration (selection) when its
// derived class is not dependent, matching clang:
// - Case (a): plain derived class first selected under `FENV_ACCESS ON` and
//   odr-used outside -> `strictfp`.
// - Case (b): plain derived class first selected outside and odr-used under
//   `FENV_ACCESS ON` -> not `strictfp`.
// - Case (c): concrete class template specialization first selected under
//   `FENV_ACCESS ON` inside a function template and odr-used outside ->
//   `strictfp`.
//@ expect: ir
//@ args: -std=c++23 -Wno-unknown-pragmas

struct B {
  double d;
  B(double x) : d(x * 3.0) {}
};

// Case (a): first selected under FENV_ACCESS ON, defined outside -> strictfp.
struct DA : B { using B::B; };
void fa1() {
#pragma STDC FENV_ACCESS ON
  (void)noexcept(DA(1.0));
}
DA ga(double x) { return DA(x); }

// Case (b): first selected outside, defined under FENV_ACCESS ON -> not strictfp.
struct DB : B { using B::B; };
void fb0() { (void)noexcept(DB(1.0)); }
double fb2(double x) {
#pragma STDC FENV_ACCESS ON
  DB d(x);
  return d.d;
}

// Case (c): template specialization first selected under FENV_ACCESS ON in a
// function template, defined outside -> strictfp.
template <class> struct DC : B { using B::B; };
template <class T> double hc(double x) {
#pragma STDC FENV_ACCESS ON
  (void)noexcept(DC<int>(1.0));
  return x;
}
template double hc<int>(double);
DC<int> gc(double x) { return DC<int>(x); }

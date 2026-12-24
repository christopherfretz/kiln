// [temp.res.general]/6, [expr.const]/21-22, [temp.inst]/5: a
// constant-expression of a template definition that is not dependent is
// checked there, so the constexpr function specializations it names are
// instantiated although the template never is, also in an operand the value
// does not need. One that is ill-formed is an error (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 40:54 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 51:9 note "in instantiation of function template specialization 'bad<1>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 52:14 note "in instantiation of function template specialization 'bad<2>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '3 < 0'"
//@ diag: 53:17 note "in instantiation of function template specialization 'bad<3>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '4 < 0'"
//@ diag: 54:22 note "in instantiation of function template specialization 'bad<4>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '5 < 0'"
//@ diag: 55:14 note "in instantiation of function template specialization 'bad<5>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '6 < 0'"
//@ diag: 55:34 note "in instantiation of function template specialization 'bad<6>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '7 < 0'"
//@ diag: 56:6 note "in instantiation of function template specialization 'bad<7>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '8 < 0'"
//@ diag: 57:12 note "in instantiation of function template specialization 'bad<8>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '9 < 0'"
//@ diag: 58:17 note "in instantiation of function template specialization 'bad<9>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '10 < 0'"
//@ diag: 59:22 note "in instantiation of function template specialization 'bad<10>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '11 < 0'"
//@ diag: 60:42 note "in instantiation of function template specialization 'bad<11>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '12 < 0'"
//@ diag: 62:43 note "in instantiation of function template specialization 'bad<12>' requested here"
//@ diag: 40:54 error "static assertion failed due to requirement '13 < 0'"
//@ diag: 63:45 note "in instantiation of function template specialization 'bad<13>' requested here"
//@ diag: 45:50 error "static assertion failed due to requirement '14 < 0'"
//@ diag: 65:26 note "in instantiation of member function 'Cl<14>::operator int' requested here"
//@ diag: 46:54 error "static assertion failed due to requirement '15 < 0'"
//@ diag: 66:33 note "in instantiation of member function 'Cl<15>::operator+' requested here"
//@ diag: 47:43 error "static assertion failed due to requirement '16 < 0'"
//@ diag: 67:32 note "in instantiation of member function 'Cl<16>::m' requested here"
template <int N> constexpr int bad() { static_assert(N < 0); return 1; }
template <int N> int nc() { static_assert(N < 0); return 1; }
template <int> struct TA {};
template <int N> struct Cl {
  constexpr Cl(int) {}
  constexpr operator int() const { static_assert(N < 0); return 1; }
  constexpr int operator+(int) const { static_assert(N < 0); return 1; }
  constexpr int m() const { static_assert(N < 0); return 1; }
};

template <class T> int k() {
  int a[bad<1>()];
  int b[1 || bad<2>()];
  static_assert(bad<3>() == 1);
  static_assert(1 || bad<4>());
  enum { A = bad<5>(), B = (1 || bad<6>()) };
  TA<bad<7>()> c;
  TA<(1 || bad<8>())> d;
  if constexpr (bad<9>() == 1) return 1;
  if constexpr (1 || bad<10>()) return 1;
  return sizeof(static_cast<int (*)[1 || bad<11>()]>(nullptr));
}
template <class T> int n1() noexcept(1 || bad<12>());
template <class T> struct Q { alignas((1 || bad<13>()) * 8) char c; };
template <class T> int k1() {
  static_assert(1 || int(Cl<14>(1)));
  static_assert(1 || (Cl<15>(1) + 1));
  static_assert(1 || Cl<16>(1).m());
  return 1;
}
// Not constexpr: not needed for constant evaluation.
template <class T> int k2() {
  static_assert(1 || nc<21>());
  int a[1 || nc<22>()];
  return 1;
}

// [class.friend]/3, [temp.friend]/1.1 (WP-5992): `friend class ::acme::Y;`
// and `template <class T> friend class ::acme::Z;` befriend the class and
// the class template of `acme` only: a class of the same name in the global
// namespace, another class of `acme` and a specialization of another
// template are denied access, for a class and for a class template.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 36:30 error "'n' is a private member of 'S'"
//@ diag: 28:20 note "implicitly declared private here"
//@ diag: 37:35 error "'n' is a private member of 'D<int>'"
//@ diag: 33:20 note "implicitly declared private here"
//@ diag: 40:30 error "'n' is a private member of 'S'"
//@ diag: 28:20 note "implicitly declared private here"
//@ diag: 44:30 error "'n' is a private member of 'S'"
//@ diag: 28:20 note "implicitly declared private here"
//@ diag: 45:35 error "'n' is a private member of 'D<int>'"
//@ diag: 33:20 note "implicitly declared private here"
//@ diag: 48:30 error "'n' is a private member of 'S'"
//@ diag: 28:20 note "implicitly declared private here"
namespace acme {
class Y;
template <class T> class Z;
} // namespace acme
class S {
  friend class ::acme::Y;
  template <class T> friend class ::acme::Z;
  static const int n = 1;
};
template <class U> class D {
  friend class ::acme::Y;
  template <class T> friend class ::acme::Z;
  static const int n = 1;
};
class Y {
  static int s() { return S::n; }
  static int d() { return D<int>::n; }
};
template <class T> class Z {
  static int s() { return S::n; }
};
namespace acme {
class Other {
  static int s() { return S::n; }
  static int d() { return D<int>::n; }
};
template <class T> class OtherZ {
  static int s() { return S::n; }
};
} // namespace acme

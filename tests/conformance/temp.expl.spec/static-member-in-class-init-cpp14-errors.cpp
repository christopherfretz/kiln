// [class.static.data]/3 (C++14): before C++17 a `static constexpr` data member
// is not implicitly inline, so its in-class initializer is instantiated with
// the class just like `static const`. Providing another initializer on an
// explicit specialization is rejected as a duplicate initializer.
//@ std: c++14
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:37 error "static data member 's' already has an initializer"
//@ diag: 15:24 note "previous initialization is here"
//@ diag: 22:41 error "static data member 's' already has an initializer"
//@ diag: 20:28 note "previous initialization is here"
//@ diag: 27:37 error "static data member 's' already has an initializer"
//@ diag: 25:28 note "previous initialization is here"
template <class T> struct M1 {
  static const int s = 1;
};
template <> const int M1<char>::s = 53;

template <class T> struct M2 {
  static constexpr int s = 1;
};
template <> constexpr int M2<char>::s = 53;

template <class T> struct M3 {
  static constexpr int s = 1;
};
template <> const int M3<char>::s = 53;

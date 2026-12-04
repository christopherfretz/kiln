// [class.static.data]/3, [temp.expl.spec]/14 (C++14): an explicit
// specialization declaration without an initializer of a C++14 `static const`
// or `static constexpr` member with an in-class initializer keeps the in-class
// constant value and emits an `external constant` declaration (not a
// definition).
//@ std: c++14
//@ expect: ir
template <class T> struct M1 {
  static const int s = 1;
};
template <> const int M1<char>::s;

template <class T> struct M2 {
  static constexpr int s = 2;
};
template <> const int M2<char>::s;

int val() { return M1<char>::s + M2<char>::s; }
const int *addr1() { return &M1<char>::s; }
const int *addr2() { return &M2<char>::s; }

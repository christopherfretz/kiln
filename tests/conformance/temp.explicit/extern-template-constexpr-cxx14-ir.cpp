// [temp.explicit]/12,14 (WP-4180): in C++14 mode, `static constexpr` is not
// implicitly `inline`, so after `extern template struct A<int>;`, a member with
// only an in-class initializer (or an out-of-line definition carrying an
// initializer) is `available_externally constant`, whereas one with an
// initializer-less out-of-line definition (`template<class T> constexpr int
// A<T>::v_ool;`) stays `external constant`.
//@ expect: ir
//@ std: c++14

template <class T> struct A {
  static constexpr int v = 1;
  static constexpr int v_ool = 2;
  static const int ci = 3;
  static const int ci_ool_init;
  static const int ci_ool_noinit = 4;
};
template <class T> constexpr int A<T>::v_ool;
template <class T> const int A<T>::ci_ool_init = 5;
template <class T> const int A<T>::ci_ool_noinit;

extern template struct A<int>;

const int *f1() { return &A<int>::v; }
const int *f2() { return &A<int>::v_ool; }
const int *f3() { return &A<int>::ci; }
const int *f4() { return &A<int>::ci_ool_init; }
const int *f5() { return &A<int>::ci_ool_noinit; }

// [temp.explicit], GNU `weak` (WP-3952): an out-of-class `__attribute__((weak))`
// template member definition seen before `extern template` produces an
// `extern_weak` declaration, while inline weak members/templates emit `weak`
// definitions and non-extern instantiations emit `weak` definitions with comdat.
//@ expect: ir
//@ std: c++20
template <class T> struct X {
  __attribute__((weak)) int f() { return 1; }
  int g();
  int h() { return 3; }
  __attribute__((weak)) ~X() {}
  static int sg();
};
template <class T> __attribute__((weak)) int X<T>::g() { return 2; }
template <class T> __attribute__((weak)) int X<T>::sg() { return 4; }
extern template struct X<int>;
int usex(X<int> &x) { return x.f() + x.g() + x.h() + X<int>::sg(); }
void usexd() { X<int> x; }

template <class T> __attribute__((weak)) inline T wt(T t) { return t; }
extern template int wt<int>(int);
int usewt() { return wt(1); }

template <class T> struct Z {
  int g();
  static int sdata;
};
template <class T> __attribute__((weak)) int Z<T>::g() { return 2; }
template <class T> __attribute__((weak)) int Z<T>::sdata = 9;
int usez(Z<int> &z) { return z.g() + Z<int>::sdata; }

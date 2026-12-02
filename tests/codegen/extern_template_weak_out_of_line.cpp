// [temp.explicit], GNU `weak` (WP-3952): a non-inline template member function
// (ordinary or static) whose `__attribute__((weak))` appears only on its
// out-of-class definition before `extern template` is declared `extern_weak`;
// if `extern template` precedes the out-of-class weak definition, it stays
// `external`. Inline weak template members and function templates under
// `extern template` still emit `weak` definitions (without trivial comdats;
// destructors keep their `D5` comdat + `D1` alias). Non-extern instantiations
// with out-of-class weak definitions (member functions and static data
// members) emit `weak` with comdat.
template <class T> struct X {
  __attribute__((weak)) int f() { return 1; }
  int g();
  int h() { return 3; }
  __attribute__((weak)) ~X() {}
  static int sg();
  static int sdata;
  template <class U> int mt(U);
};
template <class T> __attribute__((weak)) int X<T>::g() { return 2; }
template <class T> __attribute__((weak)) int X<T>::sg() { return 4; }
template <class T> __attribute__((weak)) int X<T>::sdata = 5;
template <class T> template <class U> __attribute__((weak)) int X<T>::mt(U) { return 6; }

extern template struct X<int>;
int usex(X<int> &x) { return x.f() + x.g() + x.h() + X<int>::sg() + X<int>::sdata + x.mt(0); }
void usexd() { X<int> x; }

template <class T> struct A {
  static __attribute__((weak)) int s_in;
  int m_out_inl();
};
template <class T> __attribute__((weak)) inline int A<T>::m_out_inl() { return 7; }
extern template struct A<int>;
int usea(A<int> &a) { return A<int>::s_in + a.m_out_inl(); }

// Reverse order: `extern template` before out-of-class weak definition.
template <class T> struct Y {
  int g();
};
extern template struct Y<int>;
template <class T> __attribute__((weak)) int Y<T>::g() { return 2; }
int usey(Y<int> &y) { return y.g(); }

// Non-extern template instantiation of weak out-of-class members.
template <class T> struct Z {
  int g();
  static int sdata;
};
template <class T> __attribute__((weak)) int Z<T>::g() { return 2; }
template <class T> __attribute__((weak)) int Z<T>::sdata = 9;
int usez(Z<int> &z) { return z.g() + Z<int>::sdata; }

template <class T> __attribute__((weak)) inline T wt(T t) { return t; }
extern template int wt<int>(int);
int usewt() { return wt(1); }

template <class T> T wt2(T t);
extern template int wt2<int>(int);
template <class T> __attribute__((weak)) T wt2(T t) { return t; }
int usewt2() { return wt2(1); }

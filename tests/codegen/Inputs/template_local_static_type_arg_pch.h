#pragma once

template <int *> struct X { static int *get(); };
template <int &> struct R { static int *get(); };
struct S { int a; };
template <const int &> struct RC { static int *get(); };
template <const S &> struct RS { static int *get(); };
template <int> struct TC { static int *get(); };
template <class T> int *g1() { static const int cs = 1; return RC<cs>::get(); }
template <class T> int *g3() { static const S s{1}; return RS<s>::get(); }
template <class T> int *g5() { static constexpr int N = 3; TC<N>::get(); return RC<N>::get(); }
template <class T> int *f1() { static int s; return X<&s>::get(); }
template <class T> int *f3() { static int s; return R<s>::get(); }
template <class T> int *f5() {
  static int s;
  auto l = [](auto) { return X<&s>::get(); };
  return l(0);
}
template <class T> struct C {
  static int m;
  static const S cm;
  static int *a() { return X<&m>::get(); }
  static int *d() { return RS<cm>::get(); }
};
template <class T> int C<T>::m;
template <class T> const S C<T>::cm{2};

inline int *before_pch() { g1<char>(); return f1<char>(); }

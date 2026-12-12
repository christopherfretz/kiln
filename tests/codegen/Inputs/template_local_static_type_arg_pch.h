#pragma once

template <int *> struct X { static int *get(); };
template <int &> struct R { static int *get(); };
template <class T> int *f1() { static int s; return X<&s>::get(); }
template <class T> int *f3() { static int s; return R<s>::get(); }
template <class T> int *f5() {
  static int s;
  auto l = [](auto) { return X<&s>::get(); };
  return l(0);
}
template <class T> struct C {
  static int m;
  static int *a() { return X<&m>::get(); }
};
template <class T> int C<T>::m;

inline int *before_pch() { return f1<char>(); }

export module mod_template_local_static;
export template <int *> struct X { static int *get() { return nullptr; } };
export template <int &> struct R { static int *get() { return nullptr; } };
export template <class T> int *f1() { static int s; return X<&s>::get(); }
export template <class T> int *f3() { static int s; return R<s>::get(); }
export template <class T> int *f5() {
  static int s;
  auto l = [](auto) { return X<&s>::get(); };
  return l(0);
}
export template <class T> struct C {
  static inline int m = 0;
  static int *a() { return X<&m>::get(); }
};

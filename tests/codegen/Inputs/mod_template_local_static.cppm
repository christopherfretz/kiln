export module mod_template_local_static;
export template <int *> struct X { static int *get() { return nullptr; } };
export template <int &> struct R { static int *get() { return nullptr; } };
export struct S { int a; };
export template <const int &> struct RC { static int *get() { return nullptr; } };
export template <const S &> struct RS { static int *get() { return nullptr; } };
export template <int> struct TC { static int *get() { return nullptr; } };
export template <class T> int *g1() { static const int cs = 1; return RC<cs>::get(); }
export template <class T> int *g3() { static const S s{1}; return RS<s>::get(); }
export template <class T> int *g5() { static constexpr int N = 3; TC<N>::get(); return RC<N>::get(); }
export template <class T> int *f1() { static int s; return X<&s>::get(); }
export template <class T> int *f3() { static int s; return R<s>::get(); }
export template <class T> int *f5() {
  static int s;
  auto l = [](auto) { return X<&s>::get(); };
  return l(0);
}
export template <class T> struct C {
  static inline int m = 0;
  static inline const S cm{2};
  static int *a() { return X<&m>::get(); }
  static int *d() { return RS<cm>::get(); }
};

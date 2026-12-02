// [temp.explicit]/10, [temp.expl.spec]/2 (CWG 727, WP-4056):
// Under `extern template struct O<long>;`, class-scope explicit
// specializations of member function templates (`mt<int>()`, `mt<long>()`)
// stay `linkonce_odr` at clang 22 compat (`declare` at clang 19 compat),
// variable template specializations stay `linkonce_odr`, and members of
// class-scope class template specializations (`I<int>`, `I<int>::J<double>`)
// are declared external while their vtables stay `linkonce_odr`.
template <class T> struct O {
  template <class U> struct I {
    int g() { return 0; }
  };
  template <> struct I<int> {
    int k() { return 5; }
    inline int ki() { return 6; }
    static inline int si = 3;
    static constexpr int sc = 4;
    virtual int vf() { return 1; }
    template <class V> int tm() { return 7; }
    template <class U2> struct J {};
    template <> struct J<double> {
      int nk() { return 8; }
      virtual int jv() { return 9; }
    };
  };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() {
    static int s = 2;
    return s;
  }
  template <> constexpr int mt<long>() { return 3; }
};
template <class T> struct Q {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<int> = 2;
  template <class U> static inline int iv = 1;
  template <> inline int iv<int> = 5;
};
extern template struct O<long>;
extern template struct Q<long>;
int use() {
  int r = 0;
  O<long>::I<int> a;
  r += a.k() + a.ki() + a.si + a.sc + a.vf() + a.tm<int>();
  O<long>::I<int>::J<double> j;
  r += j.nk() + j.jv();
  O<long> ol;
  r += ol.mt<int>() + ol.mt<long>() + Q<long>::v<int> + Q<long>::iv<int>;
  return r;
}

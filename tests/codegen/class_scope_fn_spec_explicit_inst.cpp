// [temp.explicit]/10, [temp.expl.spec]/2 (CWG 727, WP-4056):
// Under `template struct O<long>;` (without use), members of `O<long>::I<int>`
// and nested `J<double>` emit `weak_odr`, while class-scope explicit
// specializations of member function templates (`mt<int>()`, `mt<long>()`)
// are omitted at clang 22 compat and emitted `weak_odr` at clang 19 compat,
// and member variable template specializations are omitted in both.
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
template struct O<long>;
template struct Q<long>;

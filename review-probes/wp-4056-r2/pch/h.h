// classic non-module class-scope explicit specialization shapes
template <class T> struct O {
  template <class U> struct I { int g() { return 0; } };
  template <> struct I<int> {
    int k() { return 5; }
    inline int ki() { return 6; }


    static inline int si = 3;
    static constexpr int sc = 4;
    virtual int vf() { return 1; }
    template <class V> int tm() { return 7; }
    template <class U2> struct J {};
    template <> struct J<double> { int nk() { return 8; } virtual int jv() { return 9; } };
  };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { static int s = 2; return s; }
  template <> constexpr int mt<long>() { return 3; }
};
template <class T> struct Q {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<int> = 2;
  template <class U> static inline int iv = 1;
  template <> inline int iv<int> = 5;
  template <class U> static inline int niv = 1;
  template <> inline int niv<int> = 6;
};
template struct O<long>;
extern template struct O<short>;
template <class T> struct V {
  template <class U> struct I {};
  template <> struct I<int> { struct N { virtual T f() { return T(1); } }; };
};
static_assert(sizeof(V<short>::I<int>::N) > 0);
extern template struct V<short>;
inline int hpre() { O<char> o; return o.mt<int>() + Q<char>::v<int>; }

export module m;
export template <class T> struct O {
  template <class U> struct I { int g() { return 0; } };
  template <> struct I<int> {
    int k() { return 5; }
    inline int ki() { return 6; }
    static inline int si = 3;
    static constexpr int sc = 4;
    virtual int vf() { return 1; }
    template <class V> int tm() { return 7; }
    template <class U2> struct J {};
    template <> struct J<double> { int nk() { return 8; } virtual int jv() { return 9; } static inline int js = 1; };
  };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { static int s = 2; return ++s; }
  template <> constexpr int mt<long>() { return 3; }
  template <> inline int mt<short>() { return 4; }
};
export template <class T> struct Q {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<int> = 2;
  template <class U> static inline int iv = 1;
  template <> inline int iv<int> = 5;
};
// user-written member specializations of O<char>: strong, owned by m
template <> template <> struct O<char>::I<short> { int k() { return 50; } virtual int vf() { return 51; } int ool(); };
int O<char>::I<short>::ool() { return 52; }
template <> template <> int O<char>::mt<char>() { return 60; }
// explicit instantiation definition in the module
export template struct O<unsigned>;
export template struct Q<unsigned>;
// non-template class with class-scope specs
export struct A {
  template <class U> int mt() { return 70; }
  template <> int mt<int>() { return 71; }
  template <class U> struct MC { virtual int f() { return 72; } };
  template <> struct MC<int> { virtual int f() { return 73; } int g(); };
};
int A::MC<int>::g() { return 74; }

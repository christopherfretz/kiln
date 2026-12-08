export module enclosing_using_owner_mod;

export template <class, int> struct P {};

export template <class T> struct OEnum : T {
  using T::V;
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)V>;
    template <class U, int K = (int)V> struct D {
      static constexpr int val = K;
    };
    static constexpr int f() { return (int)V; }
  };
};

export template <class T> struct OFT : T {
  using T::ft;
  template <class Z> static constexpr int ft(Z, int) { return 61; }
  template <class X> struct N : X {
    static constexpr int f1() { return ft<int>(1); }
    static constexpr int f2() { return ft<int>(1, 2); }
  };
};

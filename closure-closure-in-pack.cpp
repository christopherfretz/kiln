template<class T, int N> struct Arr { T a[N ? N : 1]; };
template<class... A> struct S {
  static constexpr Arr<int, sizeof...(A)> h{[] { using T = A; return (int)sizeof(T); }()...};
  constexpr int get() const { return h.a[0]; }
};
int x = S<int, char>().get();

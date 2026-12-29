export module m;
inline void f() {
  struct L {
    constexpr virtual int k() { return 2; }
  };
}

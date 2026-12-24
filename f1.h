extern "C" int printf(const char *, ...);
template <auto V> struct P { int m() { return V(0); } }; inline int use() { return P<[](int) { return 5; }>{}.m(); }

extern "C" int printf(const char *, ...);
template <class X, auto V = [](X) { return 5; }> struct cl { int m() { return V(0); } }; inline int use() { return cl<int>{}.m(); }

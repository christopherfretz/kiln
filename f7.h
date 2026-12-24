extern "C" int printf(const char *, ...);
template <class X, decltype([](X) { return 5; }) V = {}> struct cl { int m() { return V(0); } }; inline cl<int> g; inline int use() { return g.m(); }

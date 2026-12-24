extern "C" int printf(const char *, ...);
template <class X, decltype([](X) { return 5; }) V = {}> struct cl { int m() { static int n = 0; return ++n + V(0); } };
inline int use() { return cl<int>{}.m(); }
int other();

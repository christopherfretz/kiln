extern "C" int printf(const char *, ...);
template <class X, decltype([](X) { return 5; }) V = {}> struct cl { int m() { return V(0); } }; template <class T> int use() { return cl<T>{}.m(); }

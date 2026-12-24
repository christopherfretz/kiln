extern "C" int printf(const char *, ...);
template <auto V> int f() { return V(0); } inline int use() { return f<[](int) { return 5; }>(); }

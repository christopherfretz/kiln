template<class T> inline void f() {}
template __attribute__((gnu_inline)) void f<int>();

template<class T> struct S { void f(); };
template<class T> __attribute__((weak)) void S<T>::f() {}
template struct S<int>;

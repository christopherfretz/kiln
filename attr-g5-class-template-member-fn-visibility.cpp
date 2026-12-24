template<class T> struct S { void f(); };
template<class T> __attribute__((visibility("hidden"))) void S<T>::f() {}
template struct S<int>;

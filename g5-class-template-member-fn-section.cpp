template<class T> struct S { void f(); };
template<class T> __attribute__((section("sec_a"))) void S<T>::f() {}
template struct S<int>;

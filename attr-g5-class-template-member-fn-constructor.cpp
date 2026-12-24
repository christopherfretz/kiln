template<class T> struct S { static void f(); };
template<class T> __attribute__((constructor(200))) void S<T>::f() {}
template struct S<int>;

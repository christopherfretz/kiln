template<class T> struct S { static int v; };
template<class T> __attribute__((section("sec_a"))) int S<T>::v = 1;
template struct S<int>;

template<class T> struct C { int f(); };
template<class T> __attribute__((section("S"))) int C<T>::f() { return 1; }
template struct C<int>;

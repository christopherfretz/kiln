template<class T> struct C { static int m; };
template<class T> __attribute__((section("S"))) int C<T>::m = 1;
template struct C<int>;

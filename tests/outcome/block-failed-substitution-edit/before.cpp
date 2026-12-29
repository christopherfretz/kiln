struct S { using type = int; };
template<class T> auto k(int) -> decltype([](typename T::type x) { return x + 1; }) { return {}; }
template<class T> int k(long) { return 2; }
int u() { return k<int>(0) + k<S>(0)(1); }

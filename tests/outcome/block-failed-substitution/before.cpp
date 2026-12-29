template<class T> auto k(int) -> decltype([](typename T::type) {}, 1) { return 1; }
template<class T> int k(long) { return 2; }
int u() { return k<int>(0); }

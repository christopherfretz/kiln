struct Y { static constexpr bool v = true; }; constexpr bool zz(Y) { return true; }
template<class T> int f() { auto l = [](auto x) requires (T::v) || (zz(T{})) { return 1; }; return l(1); }
int k = f<Y>();

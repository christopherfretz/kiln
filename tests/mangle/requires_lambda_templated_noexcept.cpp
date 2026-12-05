template <class T> inline auto vt = [](T) noexcept(requires { [] { return T{}; }; }) { return [] { return 3; }(); };
template <class T> struct H { static inline auto l = [](T) noexcept(requires { [] { return T{}; }; }) { return [] { return 3; }(); }; };
template <class T> int vf(T) { return [](T) noexcept(requires { [] { return T{}; }; }) { return [] { return 3; }(); }(T{}); }
int use() { return vt<int>(0) + H<int>::l(0) + vf(0); }

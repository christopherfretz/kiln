template <class T> int nr(T) noexcept(requires { [] { return T{}; }; }) { return [] { return 3; }(); }
template <> inline int nr<long>(long) noexcept(requires { [] { return 1; }; }) { return [] { return 4; }(); }
inline int ni() noexcept(requires { [] {}; }) { return [] { return 1; }(); }
inline int ni2() noexcept(noexcept([] {}())) { return [] { return 1; }(); }
int use() { return nr(0) + nr(0L) + ni() + ni2(); }

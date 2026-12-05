template <class T> int b1(T) { bool b = requires { [] { return T{}; }; }; return [] { return 3; }() + b; }
inline int b2() { bool b = requires { [] { return 1; }; }; return [] { return 3; }() + b; }
template <class T> struct C { int m() { bool b = requires { [] { return T{}; }; }; return [] { return 3; }() + b; } };
template <class T> int b3(T) { auto l = [](T) noexcept(requires { [] { return T{}; }; }) { return [] { return 4; }(); }; return l(T{}) + [] { return 5; }(); }
template <class T> int b4(T) { if constexpr (requires { [] { return T{}; }; }) return [] { return 3; }(); else return 0; }
int use() { return b1(0) + b2() + C<int>{}.m() + b3(0) + b4(0); }

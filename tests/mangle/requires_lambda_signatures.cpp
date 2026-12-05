template <class T> requires requires { [] { return T{}; }; } int rc(T) { return [] { return 3; }(); }
template <class T> int trc(T) requires requires { [] { return T{}; }; } { return [] { return 3; }(); }
template <class T> auto trt(T) -> decltype(requires { [] { return T{}; }; }, 1) { return [] { return 3; }(); }
template <class T> int bod(T) { bool b = requires { [] { return T{}; }; }; return [] { return 3; }() + b; }
template <class T> auto trtn(T) noexcept(requires { [] { return T{}; }; }) -> decltype(requires { [] { return T{}; }; }, 1) { return [] { return 3; }(); }
int use() { return rc(0) + trc(0) + trt(0) + bod(0) + trtn(0); }

template <class U> struct Y { Y &operator=(const Y &) noexcept(U::nope); };
struct Z { Y<int> y; };
template <class T> int f() { if constexpr (false) return __is_nothrow_assignable(Z &, const Z &) ? 1 : 2; return 3; }
int main() { return f<int>(); }

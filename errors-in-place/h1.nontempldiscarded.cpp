template <class U> struct Y { Y() noexcept(U::nope); };
struct Z { Y<int> y; };
int f() { if constexpr (false) return __is_nothrow_constructible(Z) ? 1 : 2; return 3; }
int main() { return f(); }

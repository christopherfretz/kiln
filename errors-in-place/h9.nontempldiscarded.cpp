template <class U> struct Y { int i = U::nope; };
struct Z { Y<int> y; };
int f() { if constexpr (false) return __is_nothrow_constructible(Z) ? 1 : 2; return 3; }
int main() { return f(); }

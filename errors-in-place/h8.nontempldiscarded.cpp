template <class U> struct Y { int i = U::nope; };
int f() { if constexpr (false) return __is_nothrow_constructible(Y<int>) ? 1 : 2; return 3; }
int main() { return f(); }

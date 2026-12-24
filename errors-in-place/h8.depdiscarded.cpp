template <class U> struct Y { int i = U::nope; };
template <class T> int f() { if constexpr (sizeof(T) == 1) return __is_nothrow_constructible(Y<int>) ? 1 : 2; return 3; }
int main() { return f<int>(); }

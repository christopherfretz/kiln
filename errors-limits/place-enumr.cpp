template <class U> struct Y { Y() noexcept(U::nope); }; struct Z { Y<int> y; };
template <bool B> struct I { static constexpr int v = 3; using type = int; };
template <class T> int f() { enum { e = __is_nothrow_constructible(Z) ? 1 : 2 }; return e; }
int main() { return 3; }

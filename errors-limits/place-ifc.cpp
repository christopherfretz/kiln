template <class U> struct Y { Y() noexcept(U::nope); }; struct Z { Y<int> y; };
template <bool B> struct I { static constexpr int v = 3; using type = int; };
template <class T> int f() { if constexpr (__is_nothrow_constructible(Z)) return 1; else return 3; }
int main() { return 3; }

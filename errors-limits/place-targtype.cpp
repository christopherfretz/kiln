template <class U> struct Y { Y() noexcept(U::nope); }; struct Z { Y<int> y; };
template <bool B> struct I { static constexpr int v = 3; using type = int; };
template <class T> int f() { using A = typename I<__is_nothrow_constructible(Z)>::type; A x = 3; return x; }
int main() { return 3; }

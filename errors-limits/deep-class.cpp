template <class U> struct Bad { static constexpr bool v = U::nope; };
template <class U> struct Y { Y() noexcept(Bad<U>::v); }; struct Z { Y<int> y; };
template <class T> int f() { return __is_nothrow_constructible(Z) ? 1 : 2; }
int main() { return 3; }

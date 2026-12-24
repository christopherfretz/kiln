template <class U> struct Y { Y() noexcept(U::nope); };
struct Z { Y<int> y; };
template <class T> constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
int main() { return v<int>; }

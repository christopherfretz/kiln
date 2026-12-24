template <class U> struct Y { Y(int = U::nope) noexcept;
};
template <class T> constexpr int v = __is_nothrow_constructible(Y<int>) ? 1 : 2;
int main() { }

template <class T> struct A { friend int hid(A) { return 1; } typedef T type; };
template <class T> int f(typename A<T>::type);
auto v = f<int>;
decltype(f<int>(1)) w = 1;
template <class T> constexpr bool c = ^^w != ^^T;
static_assert(c<int>);
template <class T> constexpr bool d = &w != nullptr;
static_assert(d<int>);

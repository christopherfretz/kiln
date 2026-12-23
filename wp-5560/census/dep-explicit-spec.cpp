using info = decltype(^^int);
int f();
template<class T> consteval info a() { return ^^f; }
template<> consteval info a<int>() { return ^^f; }
constexpr info u = a<int>(), w = a<long>();

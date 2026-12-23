using info = decltype(^^int);
template<class T> struct CT { int a; static int s; int g(); };
template<class T> consteval info a1() { return ^^CT<T>::a; }
template<class T> auto c1() { return &CT<T>::a; }
constexpr info u = a1<int>();
auto z = c1<int>();

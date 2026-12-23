namespace std { template <class T> struct tuple_size; template <unsigned long I, class T> struct tuple_element; }
struct T { int x, y; template <unsigned long I> constexpr int get() const { return I ? y : x; } };
template <> struct std::tuple_size<T> { static constexpr unsigned long value = 2; };
template <unsigned long I> struct std::tuple_element<I, T> { using type = int; };
constexpr T gt{1, 2};
template <class U> int f() { int r = 0; template for (auto v : gt) { r += v; } return r; }
int u = f<int>();
template <class U> int g() { int r = 0; constexpr T t{1, 2}; template for (constexpr auto v : t) { r += v; } return r; }

// the coordinator's third variable: a LOCAL constexpr tuple-like object, constexpr elements
namespace std { template <class T> struct tuple_size; template <unsigned long I, class T> struct tuple_element; }
struct P { int x, y; template <unsigned long I> constexpr const int &get() const { return I ? y : x; } };
template <> struct std::tuple_size<P> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_size<const P> { static constexpr unsigned long value = 2; };
template <unsigned long I> struct std::tuple_element<I, P> { using type = int; };
template <unsigned long I> struct std::tuple_element<I, const P> { using type = const int; };
int f() { int r = 0; constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
template <class T> int g() { int r = 0; constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
int u = g<int>();

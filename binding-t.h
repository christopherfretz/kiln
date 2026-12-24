namespace std { template<class T> struct tuple_size; template<class T> struct tuple_size<const T> : tuple_size<T> {};
template<decltype(sizeof 0) I, class T> struct tuple_element; template<decltype(sizeof 0) I, class T> struct tuple_element<I, const T> { using type = const typename tuple_element<I, T>::type; }; }
struct T { int x; };
template<> struct std::tuple_size<T> { static constexpr int value = 2; };
template<decltype(sizeof 0) I> struct std::tuple_element<I, T> { using type = int; };
template<int I> constexpr int get(const T &) { if constexpr (I == 0) return 7; else return 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0; }
constexpr T t{1};
const auto &[a, b] = t;

namespace std { using size_t = decltype(sizeof 0); template<class T> struct tuple_size; template<size_t I, class T> struct tuple_element; }
struct P { int x; template<int I> constexpr int get() const { return x + I; } };
template<> struct std::tuple_size<const P> { static constexpr size_t value = 2; };
template<std::size_t I> struct std::tuple_element<I, const P> { using type = const int; };
extern const int &later;
int before() { return later; }
int early = 9;
const auto [p, q] = P{5};
int main() { static const auto [m, n] = P{7}; return p * 10 + q + m + n; }

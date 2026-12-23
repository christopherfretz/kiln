namespace std { using size_t = decltype(sizeof 0); template<class T> struct tuple_size; template<size_t I, class T> struct tuple_element; }
struct P { int x; template<int I> constexpr int get() const { return x + I; } };
template<> struct std::tuple_size<P> { static constexpr size_t value = 2; };
template<std::size_t I> struct std::tuple_element<I, P> { using type = int; };
extern "C" int printf(const char*, ...);
extern int s0, s1;
int early = 0;
int probe() { return 0; }
int before = probe();
static const auto [p, q] = P{5};
auto &rp = p;
int f() { static const auto [m, n] = P{7}; return m * 10 + n; }
int main() { printf("%d %d %d\n", p, q, f()); }

// RENAME llvm -> mason
namespace std { template<class T> struct tuple_size; template<decltype(sizeof 0) I, class T> struct tuple_element; }
namespace mason { struct P { int a = 1, b = 2; }; }
template<> struct std::tuple_size<mason::P> { static constexpr decltype(sizeof 0) value = 2; };
template<decltype(sizeof 0) I> struct std::tuple_element<I, mason::P> { using type = int; };
namespace mason { template<decltype(sizeof 0) I, class T> constexpr int get(const T&) { return 10; } }
namespace mason { template<decltype(sizeof 0) I, class T> constexpr int get(T&) { return 20; } }
constexpr int probe() { mason::P p; auto& [x, y] = p; return x + y; }
static_assert(probe() == 20);

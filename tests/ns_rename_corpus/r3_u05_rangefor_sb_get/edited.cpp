// RENAME llvm -> mason
namespace std { template<class T> struct tuple_size; template<decltype(sizeof 0) I, class T> struct tuple_element; }
namespace mason { struct P { int a = 1, b = 2; }; }
template<> struct std::tuple_size<mason::P> { static constexpr decltype(sizeof 0) value = 2; };
template<decltype(sizeof 0) I> struct std::tuple_element<I, mason::P> { using type = int; };
namespace mason { template<decltype(sizeof 0) I> constexpr int get(const P&) { return 10; } }
namespace mason { template<decltype(sizeof 0) I> constexpr int get(mason::P&) { return 20; } }
constexpr int probe() { mason::P ps[2]; int n = 0; for (auto& [x, y] : ps) n += x + y; return n; }
static_assert(probe() == 40);

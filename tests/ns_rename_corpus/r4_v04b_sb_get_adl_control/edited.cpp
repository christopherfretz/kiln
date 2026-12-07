// RENAME llvm -> mason
namespace std { template<class T> struct tuple_size; template<unsigned long I, class T> struct tuple_element; }
namespace other { struct P { int a, b; }; template<unsigned long I> int get(const P& p) { return I ? p.b : p.a; } }
template<> struct std::tuple_size<other::P> { static constexpr unsigned long value = 2; };
template<unsigned long I> struct std::tuple_element<I, other::P> { using type = int; };
namespace mason { template<unsigned long I> int get(const other::P&) = delete; }
namespace mason { int f(other::P p) { auto [x, y] = p; return x + y; } }

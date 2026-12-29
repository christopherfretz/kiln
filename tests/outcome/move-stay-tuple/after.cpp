namespace acme { inline int seen() { return 0; } }
namespace legacy {
struct T { int v; template<unsigned long> int get() const { return v; } };
}
namespace std {
template<class> struct tuple_size;
template<unsigned long, class> struct tuple_element;
template<> struct tuple_size<legacy::T> { static constexpr int value = 1; };
template<> struct tuple_element<0, legacy::T> { using type = int; };
}
namespace legacy {
inline T t{1};
auto [m] = t;
}
namespace acme {
inline int f() { return 1; }
}

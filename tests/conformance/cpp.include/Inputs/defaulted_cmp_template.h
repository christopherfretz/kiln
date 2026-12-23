struct E { int v; static constexpr bool any = true; };
template <class T> constexpr bool operator==(const T&, const T&) requires T::any { return true; }
namespace n {
constexpr bool operator==(const E& a, const E& b) { return a.v + 1 == b.v; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
template <class T> struct F { T m; friend bool operator==(const F&, const F&) = default; };
template <class T> struct S {
  template <class U> struct M { T m; U u; bool operator==(const M&) const = default; };
};
// Specialized here: `I` only by naming a complete type, `J` also by a use.
template <class T> struct I { T m; bool operator==(const I&) const = default; };
inline I<E> i{{1}};
template <class T> struct J { T m; bool operator==(const J&) const = default; };
inline bool j() { return J<E>{{1}} == J<E>{{2}}; }
}
namespace p {
using namespace n;
template <class T> struct D { T m; bool operator==(const D&) const = default; };
}
template <class T> constexpr bool local(T a, T b) {
  using namespace n;
  struct L { T e; bool operator==(const L&) const = default; };
  return L{a} == L{b};
}
template <class T> constexpr bool lambda(T a, T b) {
  using namespace n;
  auto g = [](auto x, auto y) {
    struct L { T e; bool operator==(const L&) const = default; };
    return L{x} == L{y};
  };
  return g(a, b);
}
// Only the later `==` would fit: deleted.
namespace e { struct E { int v; }; }
template <class T> struct A { T m; bool operator==(const A&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
template <class T> concept C = requires(T a) { a == a; };
namespace q {
using n::operator==;
template <class T> struct U { T m; bool operator==(const U&) const = default; };
}
template <class T> bool block_using(T a, T b) {
  using n::operator==;
  struct L { T e; bool operator==(const L&) const = default; };
  return L{a} == L{b};
}
namespace e { struct F { int v; }; }
template <class T> bool block_decl(T a, T b) {
  bool operator==(const T&, const T&);
  struct L { T e; bool operator==(const L&) const = default; };
  return L{a} == L{b};
}

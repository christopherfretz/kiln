export module imgdcr;
export {
struct E { int v; static constexpr bool any = true; };
template <class T> constexpr bool operator==(const T&, const T&) requires T::any { return true; }
namespace n { constexpr bool operator==(const E& a, const E& b) { return a.v + 1 == b.v; } }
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
bool operator==(const e::F& a, const e::F& b) { return a.v + 1 == b.v; }
}

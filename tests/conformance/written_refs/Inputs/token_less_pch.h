// Header for token-less-pch.cpp and token-less-pch-include.cpp (spec/ast.md
// §18.15.5, WP-3957): token-less rows, their holders and a defaulted
// comparison's definition-context routes made in a precompiled prefix.
#pragma once
namespace std {
using size_t = decltype(sizeof 0);
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
} // namespace std
namespace tl {
struct I {
  int p;
  bool operator!=(const I &) const;
  I &operator++();
  int operator*() const;
};
struct R {
  I b, e;
};
I begin(R &);
I end(R &);
struct P {
  int a, b;
};
template <std::size_t N> int get(const P &p) { return N == 0 ? p.a : p.b; }
struct V {
  int x;
};
bool operator==(const V &, const V &);
} // namespace tl
template <> struct std::tuple_size<tl::P> {
  static constexpr std::size_t value = 2;
};
template <std::size_t I> struct std::tuple_element<I, tl::P> {
  using type = int;
};
namespace legacy {
using tl::operator==;
struct Eq {
  tl::V v;
  bool operator==(const Eq &) const = default;
};
template <class T> struct Box {
  T t;
  bool operator==(const Box &) const = default;
  int sum() {
    int s = 0;
    for (int x : t.r)
      s += x;
    auto [u, w] = t.p;
    return s + u + w;
  }
};
int loop(tl::R &r) {
  int s = 0;
  for (int x : r)
    s += x;
  return s;
}
} // namespace legacy
namespace direct {
using namespace tl;
struct Eq {
  tl::V v;
  bool operator==(const Eq &) const = default;
};
} // namespace direct
auto [pa, pb] = tl::P{1, 2};

// [class.compare.secondary]/2: a class derived from a comparison category is
// not one. Its own operator, found only by argument-dependent lookup, is
// selected for `(x <=> y) @ 0`, and a deleted one deletes the defaulted
// comparison; the others use the operators of the base (WP-5610).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
namespace n {
struct D : std::strong_ordering {
  friend bool operator<(D, int) = delete;
};
}
struct M {
  n::D operator<=>(const M&) const;
  bool operator<(const M&) const = default;
  bool operator>(const M&) const = default;
};
struct F {
  n::D operator<=>(const F&) const;
  friend bool operator<(const F&, const F&) = default;
  friend bool operator>(const F&, const F&) = default;
};
template <class T> struct A {
  n::D operator<=>(const A&) const;
  bool operator<(const A&) const = default;
  bool operator>(const A&) const = default;
};
template <class T> concept less = requires(const T& a) { a < a; };
template <class T> concept greater = requires(const T& a) { a > a; };
static_assert(!less<M> && !less<F> && !less<A<int>>);
static_assert(greater<M> && greater<F> && greater<A<int>>);

// [class.compare.secondary]/2: a program's own operator that takes a
// comparison category and int is a better match for `(x <=> y) @ 0` than the
// category's. Where it is deleted, or returns no bool, only the defaulted
// comparison of that operator is deleted (WP-5610).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
bool operator<(std::strong_ordering, int) = delete;
struct L {
  std::strong_ordering operator<=>(const L&) const;
  bool operator<(const L&) const = default;
  bool operator>(const L&) const = default;
  friend bool operator<=(const L&, const L&) = default;
};
namespace n {
struct X {};
X operator>(std::partial_ordering, int);
struct P {
  std::partial_ordering operator<=>(const P&) const;
  bool operator>(const P&) const = default;
  bool operator>=(const P&) const = default;
};
}
template <class T> concept less = requires(const T& a) { a < a; };
template <class T> concept greater = requires(const T& a) { a > a; };
template <class T> concept less_equal = requires(const T& a) { a <= a; };
template <class T> concept greater_equal = requires(const T& a) { a >= a; };
static_assert(!less<L> && greater<L> && less_equal<L>);
static_assert(!greater<n::P> && greater_equal<n::P>);

// Header for WP-3885 R1 / R6 / R7: operator templates brought into `legacy`
// through using-declarations, found by ADL on `legacy::F` / `legacy::K`.
#pragma once

namespace legacy {
namespace detail {
template <class E> constexpr E operator|(E a, E b) {
  return E(unsigned(a) | unsigned(b));
}
template <class T> constexpr bool operator==(T a, T b) {
  return a.v == b.v;
}
} // namespace detail
using detail::operator|;
using detail::operator==;
enum F : unsigned { fx = 1, fy = 2 };
struct K {
  int v;
};
} // namespace legacy

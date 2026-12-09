#pragma once

namespace A {
template <class T, class U = decltype([] {})> auto h(T x) { return x + 1; }
} // namespace A

namespace B {
template <class T, class U, class V = decltype([] {})>
constexpr auto h(T a, U b) {
  return static_cast<int>(a + b);
}
} // namespace B

namespace N {
template <class T, class U = decltype([] {})> int g(T x) { return x + 10; }
} // namespace N

struct C {
  template <class T, class U = decltype([] {})> static int m(T x) {
    return x + 20;
  }
};

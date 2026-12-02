#pragma once

namespace ns_deferred {
template <class T> decltype([] { return 1; }) vt{};
template <class T> auto d1 = decltype([] { return 9; }){};
template <class T> auto d2 = decltype([] { return 99; }){};
} // namespace ns_deferred

template <class T> int ta_deferred() { return ns_deferred::d1<T>(); }
template <class T> int tb_deferred() { return ns_deferred::d2<T>(); }

namespace ns_constexpr {
template <class T> constexpr decltype([] { return 4; }) xvt{};
template <class T> auto d1 = decltype([] { return 9; }){};
template <class T> auto d2 = decltype([] { return 99; }){};
} // namespace ns_constexpr

template <class T> int ta_constexpr() { return ns_constexpr::d1<T>(); }
template <class T> int tb_constexpr() { return ns_constexpr::d2<T>(); }

template <class T> struct Box {
  int n = 0;
};
template <class T> Box<decltype([] {})> counter{};

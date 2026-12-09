// [namespace.std]/6: synthetic std::forward / std::move / std::move_if_noexcept
// templates with top-level placeholder pattern return types (`decltype(auto)`
// or `auto`, including constrained and trailing forms) are not recognized as
// non-addressable builtins, matching clang even when the deduced return type
// is a reference.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

template <class T> concept Any = true;

namespace std {
template <class T> decltype(auto) forward(T& x) { return static_cast<T&&>(x); }
template <class T> Any decltype(auto) move(T&& x) { return static_cast<T&&>(x); }
template <class T> auto move_if_noexcept(T& x) -> decltype(auto) { return static_cast<T&&>(x); }
}

void f(int v) {
  auto p1 = &std::forward<int>;
  auto p2 = &std::move<int&>;
  auto p3 = &std::move_if_noexcept<int>;
  static_assert(__is_same(decltype(p1), int&& (*)(int&)));
  static_assert(__is_same(decltype(p2), int& (*)(int&)));
  static_assert(__is_same(decltype(p3), int&& (*)(int&)));
  // Calling first (deducing the return type) then taking the address still works.
  int&& r = std::forward<int>(v);
  auto p4 = &std::forward<int>;
  (void)p1; (void)p2; (void)p3; (void)p4; (void)r;
}

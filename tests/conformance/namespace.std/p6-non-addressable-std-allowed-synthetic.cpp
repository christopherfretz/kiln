// [namespace.std]/6: synthetic std::move / std::forward templates whose
// signature does not match clang's builtin recognition (non-reference return
// type, multi-parameter pattern) remain addressable.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
namespace std {
template <class T> int move(T x) { return x; }
template <class T, class... Ts> T&& forward(T&& x, Ts&&...) noexcept { return static_cast<T&&>(x); }
template <class T> T&& move_if_noexcept(T&& x, int = 0) noexcept { return static_cast<T&&>(x); }
}

void f() {
  auto p1 = &std::move<int>;
  auto p2 = &std::forward<int&>;
  auto p3 = &std::move_if_noexcept<int&>;
  (void)p1; (void)p2; (void)p3;
}

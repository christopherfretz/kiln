// [namespace.std]/6: synthetic templates with reference-to-placeholder return
// types (`auto&`, `auto&&`, `const auto&`) for std::forward / std::move /
// std::move_if_noexcept, and top-level placeholder return types for
// std::as_const / std::addressof, are recognized as non-addressable builtins
// once instantiated, matching clang.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 30:14 error "taking address of non-addressable standard library function"
//@ diag: 31:14 error "taking address of non-addressable standard library function"
//@ diag: 32:14 error "taking address of non-addressable standard library function"
//@ diag: 33:14 error "taking address of non-addressable standard library function"
//@ diag: 34:14 error "taking address of non-addressable standard library function"

namespace std {
template <class T> auto& forward(T& x) { return x; }
template <class T> auto&& move(T&& x) { return static_cast<T&&>(x); }
template <class T> const auto& move_if_noexcept(T& x) { return x; }
template <class T> decltype(auto) as_const(T& x) { return (x); }
template <class T> auto addressof(T& x) { return &x; }

template auto& forward<int>(int&);
template auto&& move<int>(int&&);
template const auto& move_if_noexcept<int>(int&);
template decltype(auto) as_const<int>(int&);
template auto addressof<int>(int&);
}

void f() {
  auto p1 = &std::forward<int>;
  auto p2 = &std::move<int>;
  auto p3 = &std::move_if_noexcept<int>;
  auto p4 = &std::as_const<int>;
  auto p5 = &std::addressof<int>;
  (void)p1; (void)p2; (void)p3; (void)p4; (void)p5;
}

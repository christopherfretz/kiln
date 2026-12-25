// [expr.static.cast]/2, [temp.inst]/5: clang leaves the body of `std::move`
// alone only when nothing needs it (std-move-completes-nothing.cpp). Its
// address (allowed before C++20), an explicit instantiation, an explicit
// specialization and a function that is no template have a body, whose cast
// completes the class; also when a call came first. A lambda and a local class
// in a body nobody needs complete nothing. WP-6353.
//@ expect: compile-ok
//@ std: c++17
//@ args: -Wno-everything
//@ skip(gcc): instantiates the body of a called std::move at the end of the unit, and an explicit instantiation completes nothing
namespace std {
template <class T> struct remove_reference {
  using type = T;
};
template <class T> struct remove_reference<T &> {
  using type = T;
};
template <class T> using remove_reference_t = typename remove_reference<T>::type;
template <class T> constexpr remove_reference_t<T> &&move(T &&t) noexcept {
  return static_cast<remove_reference_t<T> &&>(t);
}
template <class T> constexpr T &&forward(remove_reference_t<T> &t) noexcept {
  auto l = [](remove_reference_t<T> &x) -> decltype(auto) { return static_cast<T &&>(x); };
  return l(t);
}
template <class T> constexpr T &&forward_like(remove_reference_t<T> &t) noexcept {
  auto l = [](auto &x) -> decltype(auto) { return static_cast<T &&>(x); };
  return l(t);
}
template <class T> constexpr const T &as_const(T &t) noexcept {
  struct L {
    static constexpr const T &f(T &x) { return static_cast<const T &>(x); }
  };
  return L::f(t);
}
} // namespace std

template <int N> struct Tag {
  friend auto flag(Tag);
};
template <int N> struct X {
  friend auto flag(Tag<N>) { return 0; }
};
template <class T, class = void> struct Seen {
  static constexpr bool v = false;
};
template <class T> struct Seen<T, decltype((void)flag(T{}))> {
  static constexpr bool v = true;
};
#define SEEN(N, V) static_assert(Seen<Tag<N>>::v == V)

// The address, alone and after a call.
X<1> &&(*p1)(X<1> &) = std::move<X<1> &>;
SEEN(1, true);
X<2> &&c2(X<2> &x) { return std::move(x); }
X<2> &&(*p2)(X<2> &) = &std::move<X<2> &>;
SEEN(2, true);
X<3> &&(&p3)(X<3> &) = std::move<X<3> &>;
SEEN(3, true);

// An explicit instantiation, alone and after a call.
template X<4> &&std::move<X<4> &>(X<4> &) noexcept;
SEEN(4, true);
X<5> &&c5(X<5> &x) { return std::move(x); }
template X<5> &&std::move<X<5> &>(X<5> &) noexcept;
SEEN(5, true);

// An explicit specialization.
namespace std {
template <> constexpr X<6> &&move<X<6> &>(X<6> &t) noexcept { return static_cast<X<6> &&>(t); }
}
SEEN(6, true);

// Calls only; the casts stand in a lambda, a generic lambda and a local class.
X<8> &&c8(X<8> &x) { return std::move(x); }
SEEN(8, false);
X<9> &&c9(X<9> &x) { return std::forward<X<9>>(x); }
SEEN(9, false);
X<10> &&c10(X<10> &x) { return std::forward_like<X<10>>(x); }
SEEN(10, false);
const X<11> &c11(X<11> &x) { return std::as_const(x); }
SEEN(11, false);

// A function of the name that is no template.
namespace std {
inline X<7> &&move(X<7> &t) noexcept { return static_cast<X<7> &&>(t); }
}
SEEN(7, true);

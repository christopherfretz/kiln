// [expr.static.cast]/2, [namespace.std]/6: `std::move` and `std::forward` are
// builtins for clang, which does not instantiate their bodies for a call
// (other uses: std-move-body-needed.cpp), so the cast in them does not
// instantiate an ill-formed class (g++ instantiates the body at the end of the
// unit and rejects). The bodies are the libraries' own; a
// `static_cast` written by the user does complete the class
// (completes-the-class.cpp). WP-6353.
//@ expect: compile-ok
//@ skip(gcc): instantiates the bodies of std::move and std::forward
namespace std {
template <class T> struct remove_reference {
  using type = T;
};
template <class T> struct remove_reference<T &> {
  using type = T;
};
template <class T> using remove_reference_t = typename remove_reference<T>::type;
inline namespace v1 {
template <class T> constexpr remove_reference_t<T> &&move(T &&t) noexcept {
  return static_cast<remove_reference_t<T> &&>(t);
}
template <class T> constexpr T &&forward(remove_reference_t<T> &t) noexcept {
  return static_cast<T &&>(t);
}
} // namespace v1
} // namespace std

template <int N> struct Tag {
  friend auto flag(Tag);
};
template <int N> concept Seen = requires { flag(Tag<N>{}); };
template <class T, int N> struct X {
  typename T::none m;
  friend auto flag(Tag<N>) { return 0; }
};
void k(X<int, 1> &a, X<int, 2> &b, X<int, 3> &c) {
  (void)std::move(a);
  (void)std::forward<X<int, 2>>(b);
  (void)std::forward<X<int, 3> &>(c);
}
static_assert(!Seen<1> && !Seen<2> && !Seen<3>);

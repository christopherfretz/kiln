// WP-5702 pins the present answer, which rejects a valid program: the guide
// of `IntBox` from the constrained constructor template has `int` for `T`,
// so its first requirement is formed with the guide, although the other
// constructor needs no conversion of `Z` and is the only one a use with two
// arguments can choose ([expr.prim.req.general]/5).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang forms the requirement only when the constructor is checked, and accepts the program
//@ diag: 15:17 error "static assertion failed due to requirement 'is_class<int>': class wanted"
struct Z { int size() const; };
template <class T> constexpr bool is_class = __is_class(T);
template <class T> struct Need {
  // Reached with T = int.
  using type = T;
  static_assert(is_class<T>, "class wanted");
};
template <class T, class U> struct Box {
  Box(T, U, int = 0) {}
  template <class V> Box(V)
    requires requires(V v) { typename Need<T>::type; v.size(); } {}
};
template <class U> using IntBox = Box<int, U>;
IntBox b(1, Z{});

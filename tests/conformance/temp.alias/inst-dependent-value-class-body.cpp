// At clang compat 22 the argument is substituted as written, so `H<true,
// long>` is not defined for the template `f`, which is never used. clang 22
// reports the error in the class body (docs/status/deviations.md; WP-5845).
//@ expect: compile-ok
//@ args: -fclang-compat=22
//@ skip(clang): clang defines H<true, long> for the template
//@ std: c++17
template <class...> using V = void;
template <bool B, class T> struct H {
  static_assert(!B, "body");
  using type = T;
};
template <bool B, class T> using Ht = typename H<B, T>::type;
template <class T> Ht<sizeof(V<decltype(T::x)> *) != 0, long> f(T *);

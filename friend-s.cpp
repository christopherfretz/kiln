// WP-5849: the constraint of a friend that is not a template; see README.md
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class T> struct M {
  friend int g(M) requires ([](auto) {
  struct L {
    static constexpr bool f(int) requires (T::v) { return true; }
    static constexpr bool f(...) { return false; }
  };
  return L::f(0);
}(0)) { return 1; }
};
char g(...);
template <class T> auto d(T *) -> decltype(g(M<T>()));
static_assert(sizeof(d((S *)nullptr)) == sizeof(int));

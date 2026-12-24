// WP-5849: the constraint of an alias template; see README.md
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class T> requires ([](auto) {
  struct L {
    static constexpr bool f(int) requires (T::v) { return true; }
    static constexpr bool f(...) { return false; }
  };
  return L::f(0);
}(0)) using P = T;
template <class T> auto d(T *) -> P<T> *;
template <class T> char d(const T *);
static_assert(sizeof(d((S *)nullptr)) == sizeof(void *));

// WP-4245 §2.3, D7: member partial specializations capture explicit
// `(entry, enclosing_spec)` outer-bound records when the enclosing class
// specialization is instantiated, so names depending only on the outer
// parameter (`U::X`) are accounted via `specs()` and inner names (`T::Y`) via
// keyed rows (`unaccounted=0`). Also checks variable template partial
// specialization and failed matches (no key).
//@ written-refs: subst-account-member-partial.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class...> using void_t = void;
struct S1 {
  using X = int;
  using Y = long;
};
struct S2 {
  using X = short;
  using Y = char;
};
struct NoY {};

template <class U> struct Outer {
  template <class T, class = void> struct PP {
    static constexpr int v = 0;
  };
  template <class T> struct PP<T, void_t<typename U::X, typename T::Y>> {
    static constexpr int v = 1;
  };
};

template <class T, class = void> constexpr int vt = 0;
template <class T> constexpr int vt<T, void_t<typename T::Y>> = 1;

static_assert(Outer<S1>::PP<S2>::v == 1);
static_assert(Outer<S2>::PP<S1>::v == 1);
static_assert(Outer<S1>::PP<NoY>::v == 0);
static_assert(vt<S1> == 1);
static_assert(vt<NoY> == 0);

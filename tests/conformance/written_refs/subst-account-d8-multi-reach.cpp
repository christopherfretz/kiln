// WP-4245 D8: multi-element pack expansion `typename Ts::X...` over distinct
// types (2 reaches, 2 distinct rows), identical types (2 reaches, 1
// deduplicated row), and an empty pack (0 reaches, marked not-reached via
// EmptySweep) must all account cleanly (`unaccounted=0`).
//@ written-refs: subst-account-d8-multi-reach.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class...> using void_t = void;
template <class...> struct L {};
struct A {
  using X = int;
};
struct B {
  using X = long;
};
template <class Q, class = void> struct P {
  static constexpr int v = 0;
};
template <class... Ts> struct P<L<Ts...>, void_t<typename Ts::X...>> {
  static constexpr int v = 1;
};
static_assert(P<L<>>::v == 1);
static_assert(P<L<A>>::v == 1);
static_assert(P<L<A, B>>::v == 1);
static_assert(P<L<A, A>>::v == 1);

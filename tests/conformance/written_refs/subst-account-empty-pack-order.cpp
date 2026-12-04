// WP-4245 §3.1: pack-probe truncation ensures an empty pack expansion keeps no
// probe rows regardless of operand order (`F2<typename T::X, Ts>...` vs
// `F2<Ts, typename T::X>...`), and EmptySweep positively marks the skipped
// names not-reached so both produce `rows=0 unaccounted=0`. Fold expressions
// over an empty pack likewise bind the operator `(builtin)` and mark the
// skipped pattern names not-reached (`unaccounted=0`).
//@ written-refs: subst-account-empty-pack-order.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class...> using void_t = void;
template <class...> struct L {};
template <class, class> struct F2 {};
struct S {
  using X = int;
  static constexpr int k = 0;
};
template <class T, class Q, class = void> struct PA {
  static constexpr int v = 0;
};
template <class T, class... Ts>
struct PA<T, L<Ts...>, void_t<F2<typename T::X, Ts>...>> {
  static constexpr int v = 1;
};
template <class T, class Q, class = void> struct PB {
  static constexpr int v = 0;
};
template <class T, class... Ts>
struct PB<T, L<Ts...>, void_t<F2<Ts, typename T::X>...>> {
  static constexpr int v = 1;
};
template <class Q, bool = true> struct PF {
  static constexpr int v = 0;
};
template <class... Ts>
struct PF<L<Ts...>, (... && (Ts::k == 0))> {
  static constexpr int v = 1;
};
static_assert(PA<S, L<>>::v == 1);
static_assert(PB<S, L<>>::v == 1);
static_assert(PF<L<>>::v == 1);
static_assert(PF<L<S>>::v == 1);

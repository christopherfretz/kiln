// The clause in the head of a constructor template reads the constructor
// template's argument for `S`, not the class's: with `N`, which has no `f`,
// the constructor's guide is not viable and the written guide is taken. kiln
// chose `G<F>` without a diagnostic (WP-5676).
//@ std: c++20
struct F { static constexpr bool v = true; int f() const; };
struct N { static constexpr bool v = true; };
template <class T> struct G {
  template <class S> requires (requires(S y) { y.f(); requires S::v; }) G(T, S, int) {}
  G(...) {}
  static constexpr int n = sizeof(T);
};
template <class T, class S> G(T, S, long) -> G<char[7]>;
G g{F(), N(), 1};
static_assert(decltype(g)::n == 7);
G h{F(), F(), 1};
static_assert(decltype(h)::n == 1);

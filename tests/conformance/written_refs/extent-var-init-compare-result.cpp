// A defaulted `<` of built-in members evaluates `(x <=> y) < 0` (WP-5824,
// spec/ast.md §18.14.11). A program's operator found at the `= default` can be
// chosen there, so the class charges: `cert=0` in `a1` and in `a2`, where an
// explicit specialization that no row or key names changes the value. The other
// forms, among them those that stay `cert=1`, and `!=` for a defaulted `<=>`:
// `wp5824_operators_on_a_comparison_result` in kiln_parse's written_refs.rs.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-compare-result.refs

template <int N> struct I { static constexpr int n = N; };
namespace std {
struct zero { constexpr zero(int) {} };
struct strong_ordering {
  signed char v;
  static const strong_ordering less, equal, greater;
  friend constexpr bool operator==(strong_ordering a, zero) { return a.v == 0; }
  friend constexpr bool operator<(strong_ordering a, zero) { return a.v < 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::greater{1};
}
namespace a1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool operator<(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using R = I<i<T>>;
static_assert(R<int>::n == 2);
}
namespace a2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool operator<(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using R = I<i<T>>;
static_assert(R<int>::n == 1);
}

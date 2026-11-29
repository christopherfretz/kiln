// Token-less selections for structured bindings (spec/ast.md §18.15, WP-3706):
// tuple-like with member get<I>, tuple-like with ADL get<I> (and associated
// set), tuple_size and tuple_element specializations, array and aggregate
// built-in decompositions, and dependent template per-specialization rows.
//@ std: c++20
//@ written-refs: token-less-struct-bind.refs
namespace std {
using size_t = decltype(sizeof 0);
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
} // namespace std

namespace n {
struct PMem {
  int a;
  double b;
  template <std::size_t I> auto get() const {
    if constexpr (I == 0) return a;
    else return b;
  }
};
struct PAdl {
  int a;
  double b;
};
template <std::size_t I> auto get(const PAdl &p) {
  if constexpr (I == 0) return p.a;
  else return p.b;
}
struct Agg {
  int x;
  int y;
};
} // namespace n

namespace std {
template <> struct tuple_size<n::PMem> { static constexpr size_t value = 2; };
template <> struct tuple_element<0, n::PMem> { using type = int; };
template <> struct tuple_element<1, n::PMem> { using type = double; };
template <> struct tuple_size<n::PAdl> { static constexpr size_t value = 2; };
template <> struct tuple_element<0, n::PAdl> { using type = int; };
template <> struct tuple_element<1, n::PAdl> { using type = double; };
} // namespace std

void non_dep(n::PMem pm, n::PAdl pa, n::Agg ag) {
  auto [m0, m1] = pm;
  auto [a0, a1] = pa;
  int arr[2] = {1, 2};
  auto [r0, r1] = arr;
  auto [g0, g1] = ag;
  (void)m0; (void)m1; (void)a0; (void)a1; (void)r0; (void)r1; (void)g0; (void)g1;
}

template <class T> void dep_bind(T &t) {
  auto [x, y] = t;
  (void)x; (void)y;
}

void use_dep(n::PMem pm, n::PAdl pa, n::Agg ag) {
  int arr[2] = {1, 2};
  dep_bind(pm);
  dep_bind(pa);
  dep_bind(ag);
  dep_bind(arr);
}

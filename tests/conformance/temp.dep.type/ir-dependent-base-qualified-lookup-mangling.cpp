// WP-4384: under standard lookup ([temp.dep.type]/5.4), `D::NQ` and
// `typename D::NT` in `D<T> : B, T` still resolve through non-dependent base
// `B` for semantics, while clang treats them as dependent. Kiln emits
// clang-compatible Itanium mangling: `D::NQ` and `D::BQ` mangle as `sr1DE2NQ`
// / `sr1DE2BQ`, `D<T>::NQ` / `D<T>::BQ` as `sr1DIT_EE2NQ` / `sr1DIT_EE2BQ`,
// and `typename D::NT` as `N1DIT_E2NTE` (or `NNS0_IT_EE2NTE` in a namespace).
//@ expect: ir
//@ args: -std=c++26 -ftrivial-auto-var-init=uninitialized
struct B {
  static constexpr bool NQ = true;
  using NT = int;
};
struct Dep {
  static constexpr bool BQ = true;
  using BT = int;
};
template <class T> struct Base {
  static constexpr bool BQ = true;
  using BT = int;
};
template <class X, class Y> concept Same = __is_same(X, Y);

template <class T> struct D : B, T {
  void f_nq() requires (D::NQ) {}
  void f_bq() requires (D::BQ) {}
  void f_dt_nq() requires (D<T>::NQ) {}
  void f_dt_bq() requires (D<T>::BQ) {}
  void f_nt() requires Same<typename D::NT, int> {}
  void f_bt() requires Same<typename D::BT, int> {}
};

template <class T> struct C : B, Base<T> {
  void f_nq() requires (C::NQ) {}
  void f_bq() requires (C::BQ) {}
  void f_nt() requires Same<typename C::NT, int> {}
  void f_bt() requires Same<typename C::BT, int> {}
};

namespace ns {
template <class T> struct ND : B, T {
  void f_nq() requires (ND::NQ) {}
  void f_bq() requires (ND::BQ) {}
  void f_nt() requires Same<typename ND::NT, int> {}
  void f_bt() requires Same<typename ND::BT, int> {}
};
} // namespace ns

void use() {
  D<Dep> d;
  d.f_nq();
  d.f_bq();
  d.f_dt_nq();
  d.f_dt_bq();
  d.f_nt();
  d.f_bt();

  C<int> c;
  c.f_nq();
  c.f_bq();
  c.f_nt();
  c.f_bt();

  ns::ND<Dep> nd;
  nd.f_nq();
  nd.f_bq();
  nd.f_nt();
  nd.f_bt();
}

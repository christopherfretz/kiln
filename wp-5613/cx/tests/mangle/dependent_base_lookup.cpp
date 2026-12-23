// Mangling differential (WP-4384):
// under standard C++ ([temp.dep.type]/5.4), qualified lookup into a class with
// a dependent base still resolves members found in non-dependent bases, while
// clang treats them as dependent (`CXXRecordDecl::hasAnyDependentBases`). Kiln
// preserves standard lookup semantics and matches clang's Itanium mangling:
// `D::NQ` / `D::BQ` mangle as `sr1DE2NQ` / `sr1DE2BQ`, `D<T>::` as
// `sr1DIT_EE`, and `typename D::NT` as `N1DIT_E2NTE` (or `NNS0_IT_EE2NTE`).
namespace dep_base_lookup {

struct B0 {
  static constexpr bool I0Q = true;
  using I0T = int;
};

struct B : B0 {
  static constexpr bool NQ = true;
  using NT = int;
  int m = 1;
  int f() { return m; }
  static int sf() { return 2; }
  enum E { EV = 1 };
  template <class X> static constexpr bool NTV = true;
  template <class X> using NTA = X;
  template <class X> static int tf() { return 3; }
  struct Nested {
    static constexpr bool NV = true;
    using NT2 = int;
  };
};

struct Dep {
  static constexpr bool BQ = true;
  using BT = int;
  template <class X> static constexpr bool BTV = true;
  template <class X> using BTA = X;
};

template <class T> struct Base {
  static constexpr bool BQ = true;
  using BT = int;
};

template <class X, class Y> concept Same = __is_same(X, Y);
template <class X, class Y> concept Pair = true;

// 1. Class template with non-dependent base B and dependent base T.
template <class T> struct D : B, T {
  static constexpr bool OwnQ = true;
  using OwnT = int;
  using AliasD = D;

  void c_nq() requires (D::NQ) {}
  void c_i0q() requires (D::I0Q) {}
  void c_bq() requires (D::BQ) {}
  void c_ownq() requires (D::OwnQ) {}
  void c_bnq() requires (B::NQ) {}
  void c_unqual_nq() requires (NQ) {}
  void c_dt_nq() requires (D<T>::NQ) {}
  void c_dt_bq() requires (D<T>::BQ) {}
  void c_dt_ownq() requires (D<T>::OwnQ) {}
  void c_alias_nq() requires (AliasD::NQ) {}
  void c_alias_bq() requires (AliasD::BQ) {}
  void c_ev() requires (D::EV == 1) {}

  void t_nt() requires Same<typename D::NT, int> {}
  void t_i0t() requires Same<typename D::I0T, int> {}
  void t_bt() requires Same<typename D::BT, int> {}
  void t_ownt() requires Same<typename D::OwnT, int> {}
  void t_bnt() requires Same<typename B::NT, int> {}
  void t_unqual_nt() requires Same<NT, int> {}
  void t_dt_nt() requires Same<typename D<T>::NT, int> {}
  void t_dt_bt() requires Same<typename D<T>::BT, int> {}
  void t_alias_nt() requires Same<typename AliasD::NT, int> {}
  void t_sub_pair() requires Pair<typename D::NT, typename D::BT> {}
  void t_sub_ptr1() requires Pair<typename D::NT, D*> {}
  void t_sub_ptr2() requires Pair<D*, typename D::NT> {}
  void t_const() requires Same<const typename D::NT, const int> {}
  void t_ptr() requires Same<typename D::NT*, int*> {}
  void t_const_ptr() requires Same<const typename D::NT*, const int*> {}
  void t_sub_same() requires Pair<typename D::NT, typename D::NT> {}
  void t_sub_const() requires Pair<typename D::NT, const typename D::NT> {}
  void t_sub_ptr_same() requires Pair<typename D::NT*, typename D::NT*> {}
  void t_sub_ptr_ref() requires Pair<typename D::NT*, typename D::NT&> {}
  void t_sub_fn_ptr() requires Pair<void(*)(typename D::NT), void(*)(typename D::NT)> {}
  void t_sub_nested() requires Pair<typename D::Nested::NT2, typename D::Nested::NT2> {}
  void t_sub_nta() requires Pair<typename D::template NTA<int>, typename D::template NTA<long>> {}
  void t_sub_nta_same() requires Pair<typename D::template NTA<int>, typename D::template NTA<int>> {}

  void tv_ntv() requires (D::template NTV<int>) {}
  void tv_btv() requires (D::template BTV<int>) {}
  void ta_nta() requires Same<typename D::template NTA<int>, int> {}
  void ta_bta() requires Same<typename D::template BTA<int>, int> {}

  void n_nv() requires (D::Nested::NV) {}
  void n_nt2() requires Same<typename D::Nested::NT2, int> {}
  void n_bnq() requires (D::B::NQ) {}

  template <class U> void tm_nq(U) requires (D::NQ) {}
  template <class U> void tm_bq(U) requires (D::BQ) {}
  template <class U> void tm_nt(U) requires Same<typename D::NT, U> {}
  template <class U> void tm_bt(U) requires Same<typename D::BT, U> {}

  void r_this_nq() requires requires { this->NQ; } {}
  void r_this_dnq() requires requires { this->D::NQ; } {}
  void r_this_bq() requires requires { this->BQ; } {}
  void r_this_ownq() requires requires { this->OwnQ; } {}
  void r_this_bnq() requires requires { this->B::NQ; } {}
  void r_dm() requires requires { D::m; } {}
  void r_addr_dm() requires requires { &D::m; } {}
  void r_df() requires requires { D::f(); } {}
  void r_dsf() requires requires { D::sf(); } {}
  void r_dtf() requires requires { D::template tf<int>(); } {}
  void r_unqual_m() requires requires { m; } {}
  void r_unqual_f() requires requires { f(); } {}
  void r_bm() requires requires { B::m; } {}
  void r_bf() requires requires { B::f(); } {}

  void out_nq() requires (D::NQ);
  void out_bq() requires (D::BQ);
  void out_nt() requires Same<typename D::NT, int>;
};

template <class T> void D<T>::out_nq() requires (D::NQ) {}
template <class T> void D<T>::out_bq() requires (D::BQ) {}
template <class T> void D<T>::out_nt() requires Same<typename D::NT, int> {}

// 2. Dependent class template specialization base Base<T> + non-dependent B.
template <class T> struct C : B, Base<T> {
  void c_nq() requires (C::NQ) {}
  void c_bq() requires (C::BQ) {}
  void c_ct_nq() requires (C<T>::NQ) {}
  void c_ct_bq() requires (C<T>::BQ) {}
  void t_nt() requires Same<typename C::NT, int> {}
  void t_bt() requires Same<typename C::BT, int> {}
};

// 3. Dependent base first, non-dependent base second.
template <class T> struct DRev : T, B {
  void c_nq() requires (DRev::NQ) {}
  void t_nt() requires Same<typename DRev::NT, int> {}
};

// 4. Non-dependent base only (no dependent base): resolves through B.
template <class T> struct DNoDep : B {
  void c_nq() requires (DNoDep::NQ) {}
  void c_dt_nq() requires (DNoDep<T>::NQ) {}
  void t_nt() requires Same<typename DNoDep::NT, int> {}
  void t_dt_nt() requires Same<typename DNoDep<T>::NT, int> {}
};

// 5. Direct using-declarations in DUsing: direct members resolve through B.
template <class T> struct DUsing : B, T {
  using B::NQ;
  using B::NT;
  void c_nq() requires (DUsing::NQ) {}
  void t_nt() requires Same<typename DUsing::NT, int> {}
};

// 6. Partial specialization with non-dependent B and dependent T.
template <class T> struct P;
template <class T> struct P<T*> : B, T {
  void c_nq() requires (P::NQ) {}
  void c_bq() requires (P::BQ) {}
  void c_pt_nq() requires (P<T*>::NQ) {}
  void c_pt_bq() requires (P<T*>::BQ) {}
  void t_nt() requires Same<typename P::NT, int> {}
};

// 7. Nested member classes & transitive dependent bases.
template <class T> struct Outer {
  struct Mid : T {
    static constexpr bool MQ = true;
    using MT = int;
  };
  struct Inner : B, Mid {
    void c_nq() requires (Inner::NQ) {}
    void c_mq() requires (Inner::MQ) {}
    void c_bq() requires (Inner::BQ) {}
    void t_nt() requires Same<typename Inner::NT, int> {}
    void t_mt() requires Same<typename Inner::MT, int> {}
    void u_nq() requires (NQ) {}
  };
  struct Plain : B, T {
    void p1() requires (Outer::Plain::NQ) {}
    void p2() requires (Outer<T>::Plain::NQ) {}
    void pt1() requires Same<typename Outer::Plain::NT, int> {}
    void pt2() requires Same<typename Outer<T>::Plain::NT, int> {}
  };
  template <class U> struct MInner : B, U {
    void f0() requires (MInner::NQ) {}
    void f1() requires (Outer::MInner<U>::NQ) {}
    void f2() requires (Outer<T>::MInner<U>::NQ) {}
    void t0() requires Same<typename MInner::NT, int> {}
    void t1() requires Same<typename Outer<T>::MInner<U>::NT, int> {}
  };
  struct InnerNoDep : B {
    void c_nq() requires (InnerNoDep::NQ) {}
    void t_nt() requires Same<typename InnerNoDep::NT, int> {}
  };
  struct SubNoDep : InnerNoDep {
    void c_nq() requires (SubNoDep::NQ) {}
    void t_nt() requires Same<typename SubNoDep::NT, int> {}
  };
};

void use() {
  D<Dep> d;
  d.c_nq();
  d.c_i0q();
  d.c_bq();
  d.c_ownq();
  d.c_bnq();
  d.c_unqual_nq();
  d.c_dt_nq();
  d.c_dt_bq();
  d.c_dt_ownq();
  d.c_alias_nq();
  d.c_alias_bq();
  d.c_ev();
  d.t_nt();
  d.t_i0t();
  d.t_bt();
  d.t_ownt();
  d.t_bnt();
  d.t_unqual_nt();
  d.t_dt_nt();
  d.t_dt_bt();
  d.t_alias_nt();
  d.t_sub_pair();
  d.t_sub_ptr1();
  d.t_sub_ptr2();
  d.t_const();
  d.t_ptr();
  d.t_const_ptr();
  d.t_sub_same();
  d.t_sub_const();
  d.t_sub_ptr_same();
  d.t_sub_ptr_ref();
  d.t_sub_fn_ptr();
  d.t_sub_nested();
  d.t_sub_nta();
  d.t_sub_nta_same();
  d.tv_ntv();
  d.tv_btv();
  d.ta_nta();
  d.ta_bta();
  d.n_nv();
  d.n_nt2();
  d.n_bnq();
  d.tm_nq(1);
  d.tm_bq(1);
  d.tm_nt(1);
  d.tm_bt(1);
  d.r_this_nq();
  d.r_this_dnq();
  d.r_this_bq();
  d.r_this_ownq();
  d.r_this_bnq();
  d.r_dm();
  d.r_addr_dm();
  d.r_df();
  d.r_dsf();
  d.r_dtf();
  d.r_unqual_m();
  d.r_unqual_f();
  d.r_bm();
  d.r_bf();
  d.out_nq();
  d.out_bq();
  d.out_nt();

  C<int> c;
  c.c_nq();
  c.c_bq();
  c.c_ct_nq();
  c.c_ct_bq();
  c.t_nt();
  c.t_bt();

  DRev<Dep> dr;
  dr.c_nq();
  dr.t_nt();

  DNoDep<int> dn;
  dn.c_nq();
  dn.c_dt_nq();
  dn.t_nt();
  dn.t_dt_nt();

  DUsing<Dep> du;
  du.c_nq();
  du.t_nt();

  P<Dep*> p;
  p.c_nq();
  p.c_bq();
  p.c_pt_nq();
  p.c_pt_bq();
  p.t_nt();

  Outer<Dep>::Inner oi;
  oi.c_nq();
  oi.c_mq();
  oi.c_bq();
  oi.t_nt();
  oi.t_mt();
  oi.u_nq();

  Outer<Dep>::Plain op;
  op.p1();
  op.p2();
  op.pt1();
  op.pt2();

  Outer<int>::MInner<Dep> om;
  om.f0();
  om.f1();
  om.f2();
  om.t0();
  om.t1();

  Outer<Dep>::InnerNoDep oind;
  oind.c_nq();
  oind.t_nt();

  Outer<Dep>::SubNoDep osnd;
  osnd.c_nq();
  osnd.t_nt();
}

} // namespace dep_base_lookup

// 8. Global-scope class template (single-N `N1DIT_E2NTE` / `NS_IT_E2NTE`).
struct Wp4384B {
  static constexpr bool NQ = true;
  using NT = int;
};
struct Wp4384Dep {
  static constexpr bool BQ = true;
  using BT = int;
};
template <class X, class Y> concept Wp4384Same = __is_same(X, Y);
template <class X, class Y> concept Wp4384Pair = true;
template <class T> struct Wp4384D : Wp4384B, T {
  void c_nq() requires (Wp4384D::NQ) {}
  void c_bq() requires (Wp4384D::BQ) {}
  void c_dt_nq() requires (Wp4384D<T>::NQ) {}
  void c_dt_bq() requires (Wp4384D<T>::BQ) {}
  void t_nt() requires Wp4384Same<typename Wp4384D::NT, int> {}
  void t_bt() requires Wp4384Same<typename Wp4384D::BT, int> {}
  void t_sub1() requires Wp4384Pair<typename Wp4384D::NT, typename Wp4384D::BT> {}
  void t_sub2() requires Wp4384Pair<typename Wp4384D::NT, Wp4384D*> {}
  void t_sub3() requires Wp4384Pair<Wp4384D*, typename Wp4384D::NT> {}
};
void wp4384_use_global() {
  Wp4384D<Wp4384Dep> gd;
  gd.c_nq();
  gd.c_bq();
  gd.c_dt_nq();
  gd.c_dt_bq();
  gd.t_nt();
  gd.t_bt();
  gd.t_sub1();
  gd.t_sub2();
  gd.t_sub3();
}

// A non-template class is accounted like a specialization with no
// arguments (WP-5055, spec/ast.md §18.14.11): its declaration extent opens
// at its head, before its base clause, and is kept through its completion;
// the replay of its default arguments, exception specifications and default
// member initializers re-opens it, its member bodies do not. A member
// declaration (a converting constructor's parameter, a conversion
// function's result, a field, a member function's return type, a member
// typedef, a static member's initializer, an enumerator), its base clause,
// an ADL friend, a nested class (which charges its enclosing class), a
// sibling class's typedef, a local class and each late part that reads a
// missed specialization puts the class in `extent_miss`, so every key that
// reads the class charges, a trait (its read set) or not (the completion
// link). The same shapes over clean classes stay complete. Section 4 adds
// placeholder-return member bodies and member alias templates, section 5
// derived-to-base tests (the base side alone reads no definition), section 6
// re-opened extents of a class that has already missed. Known gaps
// (`unaccounted=0` while the value flips): none; the former ones in
// sections 3 and 4 charge (namespace scope, a class template's definition,
// base-query initializations).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-class-declarations.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
struct Src2 {};
struct NT { NT(const NT &); };
// `Tr<long>`, `TrB<long>` and `TrF<long>` read an unkeyed `noexcept`
// (`extent_miss`); the `C` twins are clean.
template <class T> struct Tr { using type = typename Pick<noexcept(W<T>()), Src2, int>::type; };
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrF { using type = typename Pick<noexcept(W<T>()), int, NT>::type; };
template <class T> struct TrC { using type = typename Pick<__is_same(T, long), Src2, int>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> struct TrFC { using type = typename Pick<__is_same(T, long), int, NT>::type; };

template <class T, class A> using Ctor = IC<bool, __is_constructible(T, A)>;
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
template <class T> using TC = IC<bool, __is_trivially_copyable(T)>;
template <class T> using NtDef = IC<bool, __is_nothrow_constructible(T)>;
template <class B, class T> using Base = IC<bool, __is_base_of(B, T)>;
template <class T> using Ret = decltype(((T *)0)->f());
template <class T> using MemT = typename T::type;
template <class T> using InT = typename T::In::type;
template <class T> using InCT = typename T::InC::type;
template <class T> using SV = IC<bool, T::v>;
template <class T> using EV = IC<int, T::v>;
template <class T> using AdlR = decltype(adl_f(T{}));
template <class T> struct Box { T t; };

// 1. Charged (`unaccounted=1`).
struct T6 { T6(Tr<long>::type); };
using u6 = Ctor<T6, Src2>;
struct S5 { operator TrB<long>::type() const; };
using u5 = Conv<S5, Meta>;
struct S8 { TrF<long>::type m; };
using x1 = TC<S8>;
template <class T> struct T7 { T7(typename Tr<T>::type); };
using u7 = Ctor<T7<long>, Src2>;
struct S5b { TrB<long>::type f() const; };
using r5 = Ret<S5b>;
struct MT { using type = TrB<long>::type; };
using m1 = MemT<MT>;
struct SM { static constexpr bool v = noexcept(W<long>()); };
using s1 = SV<SM>;
struct EN { enum { v = noexcept(W<long>()) }; };
using e1 = EV<EN>;
struct BC : TrB<long>::type {};
using b1 = Base<Meta, BC>;
struct AF { friend TrB<long>::type adl_f(AF); };
using f1 = AdlR<AF>;
struct Out { struct In { using type = TrB<long>::type; }; };
using n1 = MemT<Out::In>;
using n2 = InT<Out>;
struct Sib1 { using type = TrB<long>::type; };
struct Sib2 { Sib1::type f() const; };
using sb = Ret<Sib2>;
inline auto lc() {
  struct L { TrB<long>::type f() const; };
  return L{};
}
using l1 = Ret<decltype(lc())>;
using x2 = TC<Box<S8>>;
// Late parts: a default argument, an exception specification and a
// default member initializer.
struct LA { void f(int = sizeof(Tr<long>::type)); };
using p1 = TC<LA>;
struct LE { LE() noexcept(noexcept(W<long>())); };
using p2 = NtDef<LE>;
struct LN { int m = sizeof(Tr<long>::type); };
using p3 = TC<LN>;

// 2. Complete (`unaccounted=0`): the same shapes over clean classes, and a
//    member body that names a missed specialization (a body is not a
//    declaration).
struct T6C { T6C(TrC<long>::type); };
using c6 = Ctor<T6C, Src2>;
struct S5C { operator TrBC<long>::type() const; };
using c5 = Conv<S5C, Meta>;
struct S8C { TrFC<long>::type m; };
using cx1 = TC<S8C>;
template <class T> struct T7C { T7C(typename TrC<T>::type); };
using c7 = Ctor<T7C<long>, Src2>;
struct S5bC { TrBC<long>::type f() const; };
using cr5 = Ret<S5bC>;
struct MTC { using type = TrBC<long>::type; };
using cm1 = MemT<MTC>;
struct SMC { static constexpr bool v = __is_same(TrBC<long>::type, Meta); };
using cs1 = SV<SMC>;
struct ENC { enum { v = __is_same(TrBC<long>::type, Meta) }; };
using ce1 = EV<ENC>;
struct BCC : TrBC<long>::type {};
using cb1 = Base<Meta, BCC>;
struct AFC { friend TrBC<long>::type adl_f(AFC); };
using cf1 = AdlR<AFC>;
struct OutC { struct InC { using type = TrBC<long>::type; }; };
using cn1 = MemT<OutC::InC>;
using cn2 = InCT<OutC>;
struct Sib1C { using type = TrBC<long>::type; };
struct Sib2C { Sib1C::type f() const; };
using csb = Ret<Sib2C>;
inline auto lcc() {
  struct LC { TrBC<long>::type f() const; };
  return LC{};
}
using cl1 = Ret<decltype(lcc())>;
using cx2 = TC<Box<S8C>>;
struct LAC { void f(int = sizeof(TrC<long>::type)); };
using cp1 = TC<LAC>;
struct LEC { LEC() noexcept(__is_same(TrBC<long>::type, Meta)); };
using cp2 = NtDef<LEC>;
struct LNC { int m = sizeof(TrC<long>::type); };
using cp3 = TC<LNC>;
struct LB { void f() { (void)sizeof(Tr<long>::type); } };
using cp4 = TC<LB>;

// 3. A namespace-scope function found by ADL, alias used as a member's
//    return type and lambda's return type charge (declaration extents).
//    Two initializations whose constructor choice is a base query of a
//    missed class (g4, g5) charge too (WP-5058, the variable's
//    initialization has a read set).
struct Tg {};
TrB<long>::type adl_g(Tg);
template <class T> using AdlG = decltype(adl_g(T{}));
using g1 = AdlG<Tg>;
using GT = TrB<long>::type;
struct UG { GT f() const; };
using g2 = Ret<UG>;
inline auto lam = []() -> TrB<long>::type { return {}; };
template <class F> using Call = decltype((*(F *)0)());
using g3 = Call<decltype(lam)>;
struct D6 : TrB<long>::type {};
struct S58 { constexpr operator D6 *() const { return nullptr; } };
struct X58 {
  int v;
  constexpr X58(Meta *) : v(1) {}
  constexpr X58(Other *) : v(2) {}
};
struct Hold { using Tgt = X58; };
template <class T> constexpr typename T::Tgt v58{S58()};
template <class T> constexpr typename T::Tgt v58b{(D6 *)nullptr};
template <class T> using A58 = IC<int, v58<T>.v>;
template <class T> using A58b = IC<int, v58b<T>.v>;
using g4 = A58<Hold>;
using g5 = A58b<Hold>;

// 4. Placeholder return types and member alias templates (r3). The inline
//    body of a member declared with a placeholder return type (`auto`,
//    `decltype(auto)`, `-> auto`, `operator auto`, a hidden friend, a
//    member function template) decides the member's declared type: it
//    replays under the class's re-opened extent, in a nested and a local
//    class too. A member alias template's key consults its own bit and a
//    non-template class's or an explicit specialization's.
template <class T> using RetG = decltype(((T *)0)->g(0));
template <class T> using AdlH = decltype(adl_h(T{}));
template <class T> using MAT = typename T::template mty<int>;
template <class T> using MATC = typename T::template mtyc<int>;
struct DC { operator auto() const { return TrB<long>::type{}; } };
using q1 = Conv<DC, Meta>;
struct DR { auto f() const { return TrB<long>::type{}; } };
using q2 = Ret<DR>;
struct DD2 { decltype(auto) f() const { return TrB<long>::type{}; } };
using q3 = Ret<DD2>;
struct DTA { auto f() const -> auto { return TrB<long>::type{}; } };
using q4 = Ret<DTA>;
struct HF { friend auto adl_h(HF) { return TrB<long>::type{}; } };
using q5 = AdlH<HF>;
struct DTm { template <class U> auto g(U) const { return TrB<long>::type{}; } };
using q6 = RetG<DTm>;
struct ON { struct IN2 { auto f() const { return TrB<long>::type{}; } }; };
using q7 = Ret<ON::IN2>;
inline auto ld() {
  struct LD { auto f() const { return TrB<long>::type{}; } };
  return LD{};
}
using q8 = Ret<decltype(ld())>;
struct MA { template <class U> using mty = TrB<long>::type; };
using q9 = MA::mty<int>;
using q10 = MAT<MA>;
template <class T> struct XS;
template <> struct XS<int> { template <class U> using xty = TrB<long>::type; };
using q11 = XS<int>::xty<int>;
// Complete: the clean twins, and a replayed body of a member whose return
// type is written (`Meta`, `-> Meta`, a lambda's deduction inside it).
struct DCC { operator auto() const { return TrBC<long>::type{}; } };
using cq1 = Conv<DCC, Meta>;
struct DRC { auto f() const { return TrBC<long>::type{}; } };
using cq2 = Ret<DRC>;
struct DD2C { decltype(auto) f() const { return TrBC<long>::type{}; } };
using cq3 = Ret<DD2C>;
struct DTAC { auto f() const -> auto { return TrBC<long>::type{}; } };
using cq4 = Ret<DTAC>;
struct HFC { friend auto adl_h(HFC) { return TrBC<long>::type{}; } };
using cq5 = AdlH<HFC>;
struct DTmC { template <class U> auto g(U) const { return TrBC<long>::type{}; } };
using cq6 = RetG<DTmC>;
struct ONC { struct IN2C { auto f() const { return TrBC<long>::type{}; } }; };
using cq7 = Ret<ONC::IN2C>;
inline auto ldc() {
  struct LDC { auto f() const { return TrBC<long>::type{}; } };
  return LDC{};
}
using cq8 = Ret<decltype(ldc())>;
struct MAC { template <class U> using mtyc = TrBC<long>::type; };
using cq9 = MAC::mtyc<int>;
using cq10 = MATC<MAC>;
template <class T> struct XSC;
template <> struct XSC<int> { template <class U> using xtyc = TrBC<long>::type; };
using cq11 = XSC<int>::xtyc<int>;
struct DN { Meta f() const { (void)TrB<long>::type{}; return {}; } };
using cq12 = Ret<DN>;
struct DTN { auto f() const -> Meta { (void)TrB<long>::type{}; return {}; } };
using cq13 = Ret<DTN>;
struct DLm {
  int f() const {
    auto l = [] { return TrB<long>::type{}; };
    (void)l;
    return 0;
  }
};
using cq14 = Ret<DLm>;
// An out-of-line definition of a placeholder member charges (its
// declaration's extent). A namespace-scope alias template's declaration is
// its pattern's, as its head is: charged (WP-5068). So are a class
// template's non-dependent member alias template and member typedef (their
// pattern's declaration extent) and a member alias template of an implicit
// instantiation (its own bit).
struct DS { auto f() const; };
auto DS::f() const { return TrB<long>::type{}; }
using gq1 = Ret<DS>;
template <class U> using NG = TrB<long>::type;
using gq2 = NG<int>;
// Charged, no longer gaps (extent-class-template-members.cpp): a class
// template's non-dependent member alias template and typedef (its pattern's
// extent), an implicit instantiation's member alias template (its own bit).
template <class T> struct MTq { template <class U> using mtq = TrB<long>::type; };
using gq3 = MTq<int>::mtq<int>;
template <class T> struct MX { using type = TrB<long>::type; };
using gq4 = MemT<MX<int>>;
template <class T> struct MD { template <class U> using mdty = typename TrB<T>::type; };
using gq5 = MD<long>::mdty<int>;

// 5. Derivation tests (r3): a derived-to-base test reads the derived class,
//    whose subobject walk covers its bases, and the base class only when
//    that is invalid or not complete at the query (otherwise only its
//    identity is compared). A missed class on the base side alone, not
//    among the derived class's bases, leaves the answer fixed: complete. A
//    missed class among the derived class's bases, direct or indirect,
//    charges; so do a base class being defined whose extent has missed and
//    a derived class being defined or instantiated.
template <class T> struct DT : T {};
template <class T> struct DI : T { using k = Conv<DI *, TrB<long> *>; };
using h1 = Conv<Meta *, TrB<long> *>;
using h2 = Conv<Other *, S5 *>;
using h3 = Conv<Meta *, const BC *>;
struct DP : Pick<noexcept(W<long>()), TrB<long>, Other>::type {};
struct DP2 : DP {};
using h4 = Conv<DP *, TrB<long> *>;
using h5 = Conv<DP2 *, TrB<long> *>;
using h6 = Conv<DT<DP> *, TrB<long> *>;
using h7 = DI<DP>::k;
struct BD {
  using t = TrB<long>::type;
  using k1 = Conv<Meta *, BD *>;
};
struct DD : TrB<long>::type {
  using k2 = Conv<DD *, Meta *>;
};
// Complete: the clean twins. A base class being defined whose extent misses
// after the query charges at the end of the unit (`BDL`, WP-5834).
using ch1 = Conv<Meta *, TrBC<long> *>;
struct DPC : Pick<__is_same(long, long), TrBC<long>, Other>::type {};
struct DP2C : DPC {};
using ch4 = Conv<DPC *, TrBC<long> *>;
using ch5 = Conv<DP2C *, TrBC<long> *>;
using ch6 = Conv<DT<DPC> *, TrBC<long> *>;
template <class T> struct DIC : T { using k = Conv<DIC *, TrBC<long> *>; };
using ch7 = DIC<DPC>::k;
struct BDC {
  using t = TrBC<long>::type;
  using k1c = Conv<Meta *, BDC *>;
};
struct BDL {
  using k1l = Conv<Meta *, BDL *>;
  using t = TrB<long>::type;
};
struct DDC : TrBC<long>::type {
  using k2c = Conv<DDC *, Meta *>;
};

// 6. Re-opened extents keep an earlier miss (r4). The replay of a default
//    argument, a default member initializer, an exception specification and
//    a placeholder member's body re-opens the class's extent after its
//    member declarations: a class already in `extent_miss` reads as missed
//    under it, by a trait (its read set) and by a completion link. A key
//    formed in such a body and reused at namespace scope, or formed at
//    namespace scope and reused in another class's body, keeps the charge.
struct S9 { operator TrB<long>::type() const; void g(bool = Conv<S9, Meta>::value) const; };
struct S10 { operator TrB<long>::type() const; bool b = Conv<S10, Other>::value; };
struct S11 { operator TrB<long>::type() const; void h() noexcept(Conv<S11, Meta>::value); };
struct S7 {
  operator TrB<long>::type() const;
  static constexpr auto k() { using c = Conv<S7, Meta>; return c::value; }
};
struct SW {
  operator TrB<long>::type() const;
  static constexpr bool k() { using c = Conv<SW, Meta>; return c::value; }
};
struct S6 {
  TrB<long>::type f() const;
  static constexpr auto k() { using r = Ret<S6>; return __is_same(r, Meta); }
};
struct Q5 {
  auto f() const { return TrB<long>::type{}; }
  static constexpr auto k() { using r = Ret<Q5>; return __is_same(r, Meta); }
};
struct Q6 {
  auto f() const { return TrB<long>::type{}; }
  static constexpr auto k() { using r = Ret<Q6>; return __is_same(r, Meta); }
};
using z1 = Ret<Q6>;
struct Q7 { auto f() const { return TrB<long>::type{}; } };
using z2 = Ret<Q7>;
struct U7 { static constexpr auto k() { using r = Ret<Q7>; return __is_same(r, Meta); } };
// Complete: the clean twins.
struct S12c { operator Meta() const; void g(bool = Conv<S12c, Meta>::value) const; };
struct S9C { operator TrBC<long>::type() const; void g(bool = Conv<S9C, Meta>::value) const; };
struct S10C { operator TrBC<long>::type() const; bool b = Conv<S10C, Other>::value; };
struct S11C { operator TrBC<long>::type() const; void h() noexcept(Conv<S11C, Meta>::value); };
struct S7C {
  operator TrBC<long>::type() const;
  static constexpr auto k() { using c = Conv<S7C, Meta>; return c::value; }
};
struct SWC {
  operator TrBC<long>::type() const;
  static constexpr bool k() { using c = Conv<SWC, Meta>; return c::value; }
};
struct S6C {
  TrBC<long>::type f() const;
  static constexpr auto k() { using r = Ret<S6C>; return __is_same(r, Meta); }
};
struct Q5C {
  auto f() const { return TrBC<long>::type{}; }
  static constexpr auto k() { using r = Ret<Q5C>; return __is_same(r, Meta); }
};
struct Q6C {
  auto f() const { return TrBC<long>::type{}; }
  static constexpr auto k() { using r = Ret<Q6C>; return __is_same(r, Meta); }
};
using cz1 = Ret<Q6C>;
struct Q7C { auto f() const { return TrBC<long>::type{}; } };
using cz2 = Ret<Q7C>;
struct U7C { static constexpr auto k() { using r = Ret<Q7C>; return __is_same(r, Meta); } };

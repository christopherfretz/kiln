// Mangling differential (Itanium C++ ABI 5.1.5, [temp.local]/1,
// [temp.dep.type]/6; WP-4303): a bare injected-class-name qualifier `C::`
// in an unresolved name mangles as the bare class name `1C` (clang's
// `case Type::InjectedClassName`), whereas an explicit template-id `C<T>::`
// keeps its template arguments (`1CIT_E`). Qualified references through an
// unentered dependent member class or enumeration (`In::Q`, `C::In::Q`,
// `C<T>::In::Q`, `C::E::e1`) mangle as unresolved names (`sr...`), while
// members of an enclosing class (`C::sv`, `Outer::ov`, `In::Q` inside `In`)
// remain direct `DeclRefExpr`s (`L_Z...E`).
struct B {
  static constexpr int value = 4;
  static constexpr int other = 5;
  using type = int;
  template <class X> struct M {
    static constexpr int v = 7;
    using mtype = X;
  };
  template <class X> static constexpr int vt = 11;
  template <class X> static constexpr int ft() { return 12; }
  template <class X> using al = B;
  static constexpr int fn0() { return 1; }
};

struct B2 {
  struct Sub {
    static constexpr int x = 9;
  };
};

template <int N> struct Tag {};
template <class T> struct Box {};
template <template <class> class TT> struct UseTT {
  static constexpr int v = 1;
};

template <class T> struct C : T {
  using Self = C;
  using SelfT = C<T>;
  struct In : T {
    static constexpr int Q = 4;
    static constexpr int R = 5;
    using type = int;
    using InAlias = In;
    enum IE { ie1 = 1 };
    int ih1() requires (In::value == 4) { return 1; }
    int ih2() requires (C::In::value == 4) { return 2; }
    int ih3() requires (C<T>::In::value == 4) { return 3; }
    int ih4() requires (In::Q == 4) { return 4; }
    int ih5() requires (InAlias::value == 4) { return 5; }
  };
  using OuterInAlias = In;
  enum E { e1 = 1 };
  enum class SE { se1 = 1 };
  template <class X> struct CM {
    static constexpr int v = 9;
    using type = X;
  };
  static constexpr int sv = 4;

  // Core trailing requires-clause cases: bare C vs written C<T>
  int h1() requires (In::Q == 4) { return 1; }
  int h2() requires (C::In::Q == 4) { return 2; }
  int h3() requires (C<T>::In::Q == 4) { return 3; }
  int h4() requires (C::E::e1 == 1) { return 4; }
  int h4b() requires (C<T>::E::e1 == 1) { return 4; }
  int h4c() requires (E::e1 == 1) { return 4; }
  int h4d() requires (SE::se1 == SE::se1) { return 4; }
  int h4e() requires (C::SE::se1 == C::SE::se1) { return 4; }
  int h4f() requires (C<T>::SE::se1 == C<T>::SE::se1) { return 4; }
  int h4g() requires (C::In::IE::ie1 == 1) { return 4; }
  int h5() requires (C::value == 4) { return 5; }
  int h5b() requires (C<T>::value == 4) { return 5; }
  int h6() requires (T::value == 4) { return 6; }
  int h7() requires (C::sv == 4) { return 7; }
  int h7b() requires (C<T>::sv == 4) { return 7; }
  int h8() requires (C::template M<T>::v == 7) { return 8; }
  int h8b() requires (C<T>::template M<T>::v == 7) { return 8; }
  int h9() requires (C::template CM<T>::v == 9) { return 9; }
  int h9b() requires (C<T>::template CM<T>::v == 9) { return 9; }
  int h10() requires (C::fn0() == 1) { return 10; }
  int h10b() requires (C<T>::fn0() == 1) { return 10; }
  int h11() requires (C::C::value == 4) { return 11; }

  // Substitutions: bare 1C does not emit T_, while 1CIT_E does
  int s1() requires (C::value == 4 && C::other == 5) { return 1; }
  int s2() requires (C<T>::value == 4 && C<T>::other == 5) { return 2; }
  int s3() requires (C::In::Q == 4 && C::In::R == 5) { return 3; }
  int s4() requires (C<T>::In::Q == 4 && C<T>::In::R == 5) { return 4; }

  // Typedef and decltype qualifiers preserved through unknown_specialization_nns
  int t1() requires (Self::value == 4) { return 1; }
  int t2() requires (SelfT::value == 4) { return 2; }
  int t3() requires (Self::In::Q == 4) { return 3; }
  int t4() requires (SelfT::In::Q == 4) { return 4; }
  int t5() requires (OuterInAlias::Q == 4) { return 5; }
  int t5b() requires (C::OuterInAlias::Q == 4) { return 5; }
  int t5c() requires (C<T>::OuterInAlias::Q == 4) { return 5; }
  int t6() requires (decltype(C{})::value == 4) { return 6; }
  int t7() requires (decltype(C<T>{})::value == 4) { return 7; }

  // Member access, requires-expr, sizeof, decltype, noexcept in requires
  int ma1() requires (sizeof(this->C::value) > 0) { return 1; }
  int ma2() requires (sizeof(this->C<T>::value) > 0) { return 2; }
  int rq1() requires requires { typename C::type; } { return 1; }
  int rq2() requires requires { typename C<T>::type; } { return 2; }
  int rq5() requires requires { C::value; } { return 5; }
  int rq6() requires requires { C<T>::value; } { return 6; }
  int rq7() requires requires { C::In::Q; } { return 7; }
  int rq8() requires requires { C<T>::In::Q; } { return 8; }
  int rq9() requires requires { typename C::template M<T>::mtype; } { return 9; }
  int rq10() requires requires { typename C<T>::template M<T>::mtype; } { return 10; }
  int sz1() requires (sizeof(typename C::type) == 4) { return 1; }
  int sz2() requires (sizeof(typename C<T>::type) == 4) { return 2; }
  int sz3() requires (sizeof(C::value) == 4) { return 3; }
  int sz4() requires (sizeof(C<T>::value) == 4) { return 4; }
  int dt5() requires (__is_same(decltype(C::value), const int)) { return 5; }
  int dt6() requires (__is_same(decltype(C<T>::value), const int)) { return 6; }
  int dt7() requires (__is_same(decltype(C::In::Q), const int)) { return 7; }
  int dt8() requires (__is_same(decltype(C<T>::In::Q), const int)) { return 8; }
  int nx1() requires (noexcept(C::value)) { return 1; }
  int nx2() requires (noexcept(C<T>::value)) { return 2; }
  int nx3() requires (noexcept(C::In::Q)) { return 3; }
  int nx4() requires (noexcept(C<T>::In::Q)) { return 4; }

  // Member function templates: head requires, decltype, noexcept, typename, Tag
  template <class U> requires (C::value == 4) int hr1(U) { return 1; }
  template <class U> requires (C<T>::value == 4) int hr2(U) { return 2; }
  template <class U> requires (C::In::Q == 4) int hr3(U) { return 3; }
  template <class U> requires (C<T>::In::Q == 4) int hr4(U) { return 4; }
  template <class U> decltype(C::value + U{}) md1(U) { return 0; }
  template <class U> decltype(C<T>::value + U{}) md2(U) { return 0; }
  template <class U> auto md3(U) -> decltype(C::value + U{}) { return 0; }
  template <class U> auto md4(U) -> decltype(C<T>::value + U{}) { return 0; }
  template <class U> decltype(C::In::Q + U{}) md5(U) { return 0; }
  template <class U> decltype(C<T>::In::Q + U{}) md6(U) { return 0; }
  template <class U> decltype(C::E::e1 + U{}) md7(U) { return 0; }
  template <class U> decltype(C<T>::E::e1 + U{}) md8(U) { return 0; }
  template <class U> decltype(C::template M<U>::v) md9(U) { return 0; }
  template <class U> decltype(C<T>::template M<U>::v) md10(U) { return 0; }
  template <class U> decltype(C::template CM<U>::v) md11(U) { return 0; }
  template <class U> decltype(C<T>::template CM<U>::v) md12(U) { return 0; }
  template <class U> void mnx1(U, void (*)() noexcept(C::value == sizeof(U))) {}
  template <class U> void mnx2(U, void (*)() noexcept(C<T>::value == sizeof(U))) {}
  template <class U> void mnx5(U, void (*)() noexcept(C::template M<U>::v == 7)) {}
  template <class U> void mnx6(U, void (*)() noexcept(C<T>::template M<U>::v == 7)) {}
  template <class U> void mty1(typename C::template M<U>::mtype) {}
  template <class U> void mty2(typename C<T>::template M<U>::mtype) {}
  template <class U> void mty3(Tag<C::value + sizeof(U)>) {}
  template <class U> void mty4(Tag<C<T>::value + sizeof(U)>) {}
  template <class U> void mty5(Tag<C::template M<U>::v>) {}
  template <class U> void mty6(Tag<C<T>::template M<U>::v>) {}
  template <class U> int mr1(U) requires (C::template M<U>::v == 7) { return 1; }
  template <class U> int mr2(U) requires (C<T>::template M<U>::v == 7) { return 2; }
  template <class U> int mr3(U) requires (C::In::Q == sizeof(U)) { return 3; }
  template <class U> int mr4(U) requires (C<T>::In::Q == sizeof(U)) { return 4; }
  template <class U> int f7(U u) requires (sizeof(u.C::value) > 0) { return 7; }
  template <class U> int f8(U u) requires (sizeof(u.C<T>::value) > 0) { return 8; }

  // Non-template leading/trailing decltype, noexcept, typename
  decltype(C::value) d1() { return 0; }
  decltype(C<T>::value) d2() { return 0; }
  auto d3() -> decltype(C::In::Q) { return 0; }
  auto d4() -> decltype(C::E::e1) { return e1; }
  int n1() noexcept(C::value == 4) { return 1; }
  int n2() noexcept(C::In::Q == 4) { return 2; }
  typename C::In::type ty1(typename C::In::type x) { return x; }
  typename C<T>::In::type ty2(typename C<T>::In::type x) { return x; }

  // Out-of-line definitions
  int ool1() requires (C::value == 4);
  int ool2() requires (C<T>::value == 4);
  int ool3() requires (C::In::Q == 4);
  int ool4() requires (C<T>::In::Q == 4);
};

template <class T> int C<T>::ool1() requires (C::value == 4) { return 1; }
template <class T> int C<T>::ool2() requires (C<T>::value == 4) { return 2; }
template <class T> int C<T>::ool3() requires (C::In::Q == 4) { return 3; }
template <class T> int C<T>::ool4() requires (C<T>::In::Q == 4) { return 4; }

template <class T> struct Simple {
  struct In {
    static constexpr int Q = 4;
  };
  enum E { e1 = 1 };
  static constexpr int sv = 3;
  int h1() requires (Simple::In::Q == 4) { return 1; }
  int h2() requires (Simple<T>::In::Q == 4) { return 2; }
  int h3() requires (Simple::E::e1 == 1) { return 3; }
  int h4() requires (Simple<T>::E::e1 == 1) { return 4; }
  int h5() requires (Simple::sv == 3) { return 5; }
  int h6() requires (Simple<T>::sv == 3) { return 6; }
};

template <class U> struct Outer {
  static constexpr int ov = 1;
  struct OIn {
    static constexpr int oq = 2;
  };
  template <class V> struct Inner : V {
    static constexpr int iv = 3;
    struct IIn {
      static constexpr int iq = 4;
    };
    int f1() requires (Outer::ov == 1) { return 1; }
    int f2() requires (Outer<U>::ov == 1) { return 2; }
    int f3() requires (Outer::OIn::oq == 2) { return 3; }
    int f4() requires (Outer<U>::OIn::oq == 2) { return 4; }
    int f5() requires (Inner::iv == 3) { return 5; }
    int f6() requires (Inner<V>::iv == 3) { return 6; }
    int f7() requires (Inner::IIn::iq == 4) { return 7; }
    int f8() requires (Inner<V>::IIn::iq == 4) { return 8; }
    int f9() requires (Inner::value == 4) { return 9; }
    int f10() requires (Inner<V>::value == 4) { return 10; }
    int f13() requires (Outer::template Inner<V>::value == 4) { return 13; }
    int f14() requires (Outer<U>::template Inner<V>::value == 4) { return 14; }
  };
};

template <class T, int N, template <class> class TT> struct Multi : T {
  struct In {
    static constexpr int Q = 4;
  };
  int m1() requires (Multi::value == N) { return 1; }
  int m2() requires (Multi<T, N, TT>::value == N) { return 2; }
  int m3() requires (Multi::In::Q == N) { return 3; }
  int m4() requires (Multi<T, N, TT>::In::Q == N) { return 4; }
  int m5() requires (Multi::template vt<T> == 11) { return 5; }
  int m6() requires (Multi<T, N, TT>::template vt<T> == 11) { return 6; }
  int m7() requires (Multi::template ft<T>() == 12) { return 7; }
  int m8() requires (Multi<T, N, TT>::template ft<T>() == 12) { return 8; }
  int m9() requires (Multi::template al<T>::value == 4) { return 9; }
  int m10() requires (Multi<T, N, TT>::template al<T>::value == 4) { return 10; }
};

template <class T> struct Part;
template <class T> struct Part<T*> : T {
  int k1() requires (Part::value == 4) { return 1; }
  int k2() requires (Part<T*>::value == 4) { return 2; }
};

template <class T, class U = int> struct Def : T {
  int f1() requires (Def::value == 4) { return 1; }
  int f2() requires (Def<T>::value == 4) { return 2; }
  int f3() requires (Def<T, U>::value == 4) { return 3; }
};

template <class T> struct UsingBase : T {
  using T::value;
  int u1() requires (UsingBase::value == 4) { return 1; }
  int u2() requires (UsingBase<T>::value == 4) { return 2; }
};

template <class T, class... Ts> struct Var : T {
  struct In {
    static constexpr int Q = 4;
  };
  int v1() requires (Var::value == 4) { return 1; }
  int v2() requires (Var<T, Ts...>::value == 4) { return 2; }
  int v3() requires (Var::In::Q == 4) { return 3; }
  int v4() requires (Var<T, Ts...>::In::Q == 4) { return 4; }
};

template <class T> struct Deep : T {
  int dp1() requires (Deep::Sub::x == 9) { return 1; }
  int dp2() requires (Deep<T>::Sub::x == 9) { return 2; }
};

template <class T> struct Al : T {
  template <class X> using Alias = Al<X>;
  int al1() requires (Alias<T>::value == 4) { return 1; }
};

template <class T> struct TTP : T {
  int tt1() requires (UseTT<TTP::template M>::v == 1) { return 1; }
  int tt2() requires (UseTT<TTP<T>::template M>::v == 1) { return 2; }
};

void use() {
  C<B> c;
  c.h1(); c.h2(); c.h3(); c.h4(); c.h4b(); c.h4c(); c.h4d(); c.h4e(); c.h4f(); c.h4g();
  c.h5(); c.h5b(); c.h6();
  c.h7(); c.h7b(); c.h8(); c.h8b(); c.h9(); c.h9b(); c.h10(); c.h10b(); c.h11();
  c.s1(); c.s2(); c.s3(); c.s4();
  c.t1(); c.t2(); c.t3(); c.t4(); c.t5(); c.t5b(); c.t5c(); c.t6(); c.t7();
  c.ma1(); c.ma2();
  c.rq1(); c.rq2(); c.rq5(); c.rq6(); c.rq7(); c.rq8(); c.rq9(); c.rq10();
  c.sz1(); c.sz2(); c.sz3(); c.sz4();
  c.dt5(); c.dt6(); c.dt7(); c.dt8();
  c.nx1(); c.nx2(); c.nx3(); c.nx4();
  c.hr1(0); c.hr2(0); c.hr3(0); c.hr4(0);
  c.md1(0); c.md2(0); c.md3(0); c.md4(0); c.md5(0); c.md6(0); c.md7(0); c.md8(0);
  c.md9(0); c.md10(0); c.md11(0); c.md12(0);
  c.mnx1(0, nullptr); c.mnx2(0, nullptr); c.mnx5(0, nullptr); c.mnx6(0, nullptr);
  c.mty1<int>(0); c.mty2<int>(0); c.mty3<int>({}); c.mty4<int>({});
  c.mty5<int>({}); c.mty6<int>({});
  c.mr1(0); c.mr2(0); c.mr3(0); c.mr4(0);
  c.f7(c); c.f8(c);
  c.d1(); c.d2(); c.d3(); c.d4(); c.n1(); c.n2(); c.ty1(0); c.ty2(0);
  c.ool1(); c.ool2(); c.ool3(); c.ool4();

  C<B>::In in;
  in.ih1(); in.ih2(); in.ih3(); in.ih4(); in.ih5();

  Simple<B> s;
  s.h1(); s.h2(); s.h3(); s.h4(); s.h5(); s.h6();

  Outer<int>::Inner<B> oi;
  oi.f1(); oi.f2(); oi.f3(); oi.f4(); oi.f5(); oi.f6(); oi.f7(); oi.f8();
  oi.f9(); oi.f10(); oi.f13(); oi.f14();

  Multi<B, 4, Box> m;
  m.m1(); m.m2(); m.m3(); m.m4(); m.m5(); m.m6(); m.m7(); m.m8(); m.m9(); m.m10();

  Part<B*> pt;
  pt.k1(); pt.k2();

  Def<B> d;
  d.f1(); d.f2(); d.f3();

  UsingBase<B> ub;
  ub.u1(); ub.u2();

  Var<B, int, char> v;
  v.v1(); v.v2(); v.v3(); v.v4();

  Deep<B2> dp;
  dp.dp1(); dp.dp2();

  Al<B> al;
  al.al1();

  TTP<B> ttp;
  ttp.tt1(); ttp.tt2();
}

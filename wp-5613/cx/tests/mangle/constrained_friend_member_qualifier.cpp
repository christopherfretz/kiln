// Mangling differential (WP-4351): a constrained friend template whose
// constraint names a member of the enclosing class (`In::Q`, `OutF<T>::In::Q`,
// `In::fn()`, `typename In::Ty`) via a resolved `DeclRefExpr` or non-dependent
// `ElaboratedType` qualifier does not refer to the enclosing template in clang
// 22 and mangles at namespace scope (no `F`, no class prefix), while constraints
// naming `In` directly, `T`, a dependent alias `TyT = T`, or a member variable
// template `In::VT<...>` remain member-like. Compat 19 preserves clang 19's
// syntactic qualifier check.
template <class X> concept C = true;
template <class T> struct OutF {
  struct In {
    static constexpr bool Q = true;
    static constexpr bool fn() { return true; }
    using Ty = int;
    using TyT = T;
    template <class U> static constexpr bool VT = true;

    template <class U> requires Q friend void u1(In, U) {}
    template <class U> friend void u2(In, U) requires Q {}
    template <class U> requires In::Q friend void q1(In, U) {}
    template <class U> friend void q2(In, U) requires In::Q {}
    template <class U> requires OutF<T>::In::Q friend void o1(In, U) {}
    template <class U> friend void o2(In, U) requires OutF<T>::In::Q {}
    template <class U> requires (In::fn()) friend void fn1(In, U) {}
    template <class U> friend void fn2(In, U) requires (In::fn()) {}
    template <class U> requires C<In> friend void c1(In, U) {}
    template <class U> friend void c2(In, U) requires C<In> {}
    template <class U> requires C<typename In::Ty> friend void t1(In, U) {}
    template <class U> friend void t2(In, U) requires C<typename In::Ty> {}
    template <class U> requires C<typename In::TyT> friend void tt1(In, U) {}
    template <class U> friend void tt2(In, U) requires C<typename In::TyT> {}
    template <class U> requires C<TyT> friend void ttu1(In, U) {}
    template <class U> friend void ttu2(In, U) requires C<TyT> {}
    template <class U> requires (sizeof(T) > 0) friend void s1(In, U) {}
    template <class U> friend void s2(In, U) requires (sizeof(T) > 0) {}
    template <class U> requires In::VT<U> friend void vt1(In, U) {}
    template <class U> friend void vt2(In, U) requires In::VT<U> {}
    template <class U> requires In::VT<int> friend void vti1(In, U) {}
    template <class U> friend void vti2(In, U) requires In::VT<int> {}
  };
};
template <class T> struct Single {
  static constexpr bool Q = true;
  template <class U> requires Single::Q friend void h1(Single, U) {}
  template <class U> friend void h2(Single, U) requires Single::Q {}
};
void use() {
  OutF<int>::In a;
  u1(a, 1);
  u2(a, 1);
  q1(a, 1);
  q2(a, 1);
  o1(a, 1);
  o2(a, 1);
  fn1(a, 1);
  fn2(a, 1);
  c1(a, 1);
  c2(a, 1);
  t1(a, 1);
  t2(a, 1);
  tt1(a, 1);
  tt2(a, 1);
  ttu1(a, 1);
  ttu2(a, 1);
  s1(a, 1);
  s2(a, 1);
  vt1(a, 1);
  vt2(a, 1);
  vti1(a, 1);
  vti2(a, 1);
  Single<int> b;
  h1(b, 1);
  h2(b, 1);
}

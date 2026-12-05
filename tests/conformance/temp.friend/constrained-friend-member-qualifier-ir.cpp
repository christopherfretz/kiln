// [temp.friend]/9, Itanium mangling (WP-4351): a constrained friend template
// whose constraint names a member of the enclosing class (`In::Q`, `In::fn()`,
// `typename In::Ty`) mangles at namespace scope in clang 22 (no `F`, no class
// prefix), while compat 19 keeps clang 19's syntactic qualifier behavior.
//@ expect: ir
//@ std: c++20
template <class X> concept C = true;
template <class T> struct OutF {
  struct In {
    static constexpr bool Q = true;
    static constexpr bool fn() { return true; }
    using Ty = int;
    using TyT = T;
    template <class U> static constexpr bool VT = true;

    template <class U> requires In::Q friend void q1(In, U) {}
    template <class U> friend void q2(In, U) requires In::Q {}
    template <class U> requires (In::fn()) friend void fn1(In, U) {}
    template <class U> friend void fn2(In, U) requires (In::fn()) {}
    template <class U> requires C<In> friend void c1(In, U) {}
    template <class U> friend void c2(In, U) requires C<In> {}
    template <class U> requires C<typename In::Ty> friend void t1(In, U) {}
    template <class U> friend void t2(In, U) requires C<typename In::Ty> {}
    template <class U> requires C<typename In::TyT> friend void tt1(In, U) {}
    template <class U> friend void tt2(In, U) requires C<typename In::TyT> {}
    template <class U> requires In::VT<U> friend void vt1(In, U) {}
    template <class U> friend void vt2(In, U) requires In::VT<U> {}
  };
};
void use() {
  OutF<int>::In a;
  q1(a, 1);
  q2(a, 1);
  fn1(a, 1);
  fn2(a, 1);
  c1(a, 1);
  c2(a, 1);
  t1(a, 1);
  t2(a, 1);
  tt1(a, 1);
  tt2(a, 1);
  vt1(a, 1);
  vt2(a, 1);
}

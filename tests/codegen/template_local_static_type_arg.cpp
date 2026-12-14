// [temp.dep.constexpr]/5, [temp.inst]/14 (WP-5147): the address of a
// templated entity with static storage duration is value-dependent, so a
// type naming a function template's local static (`X<&s>`) or a class
// template's static member is dependent and rebuilt by each
// specialization, which has its own entity. Kiln shared the template
// definition's type with every specialization: `f1<int>` and `f1<long>`
// both called `X<&s>::get` of the definition's `s` (`_ZZ2f1vE1s`). An
// argument naming such an object or function without `&` (a reference
// parameter, an array or function converted to a pointer) is dependent the
// same way (clang's `Declaration` argument with a dependent context), and
// so is a reference parameter bound to a constant (`RC<cs>`, `RS<m>`):
// the binding needs the object. A constant passed by value (`TC<N>`)
// stays one value for every specialization. Compared with clang 19 and 22
// (ir_vs_clang).
template <int *> struct X { static int *get(); };
template <int &> struct R { static int *get(); };
template <class> struct Y { static int *get(); };
template <int> struct Z { static int *get(); };
template <int *P> int *id();
template <int *P> int *vt = P;
template <int &P> int *vtr = &P;
struct S { int a, b; };
template <const int &> struct RC { static int *get(); };
template <const double &> struct RD { static int *get(); };
template <const S &> struct RS { static int *get(); };
template <int> struct TC { static int *get(); };
template <const int *> struct XC { static int *get(); };
template <auto &> struct RA { static int *get(); };
template <int &...> struct RP { static int *get(); };
template <class U, U> struct D { static int *get(); };
template <decltype(auto)> struct DA { static int *get(); };
template <class U> struct ident { using type = U; };
template <class U> using ref_t = U &;
template <class U, typename ident<U>::type> struct YI { static int *get(); };
template <class U, ref_t<U>> struct ZR { static int *get(); };
template <int> struct pick { using type = int &; };
template <int I, typename pick<I>::type> struct W { static int *get(); };
template <class> struct box { using type = int &; };
template <template <class> class B, typename B<int>::type> struct TT { static int *get(); };

// A pointer and a reference argument.
template <class T> int *f1() { static int s; return X<&s>::get(); }
template <class T> int *f3() { static int s; return R<s>::get(); }
// An array bound and a value computed from the address.
template <class T> int *f2() { static int s; return Y<int[&s ? 1 : 2]>::get(); }
template <class T> int *f2v() { static int s; return Z<(&s != nullptr) + 1>::get(); }
// A local class, its member function, a class nested in it.
template <class T> int *f4() { struct L {}; return Y<L>::get(); }
template <class T> int *f6() {
  static int s;
  struct L { static int *m() { return X<&s>::get(); } };
  return L::m();
}
template <class T> int *f9() {
  struct L { static int *m() { static int u; return X<&u>::get(); } };
  return L::m();
}
template <class T> int *f11() {
  static int s;
  struct L { struct M { static int *m() { return X<&s>::get(); } }; };
  return L::M::m();
}
// Generic lambdas: naming the enclosing static, owning one, nested.
template <class T> int *f5() {
  static int s;
  auto l = [](auto) { return X<&s>::get(); };
  return l(0);
}
template <class T> int *f8() {
  auto l = [](auto) { static int t; return X<&t>::get(); };
  return l(0);
}
template <class T> int *f12() {
  static int s;
  auto l = [](auto) { auto m = [](auto) { return X<&s>::get(); }; return m(0); };
  l(0);
  return l(1L);
}
int *h1() {
  auto l = [](auto) { static int t; return R<t>::get(); };
  l(0);
  return l(0L);
}
// Nested in a type argument, through an alias, through a constexpr local.
template <class T> int *f7() { static int s; return Y<X<&s>>::get(); }
template <class T> int *f10() { static int s; using A = X<&s>; return A::get(); }
template <class T> int *f13() { static int s; constexpr int *p = &s; return X<p>::get(); }
// Subobjects, an array converted to a pointer.
template <class T> int *f14() { static int arr[2]; return X<arr>::get(); }
template <class T> int *f15() { static int arr[2]; return X<&arr[1]>::get(); }
template <class T> int *f16() { static S s; return X<&s.b>::get(); }
// A function template's and a variable template's arguments.
template <class T> int *f17() { static int s; return id<&s>(); }
template <class T> int *f18() { static int s; return vt<&s>; }
template <class T> int *f19() { static int s; return vtr<s>; }
// A reference parameter bound to a constant, of any type; a constant by
// value, also next to a reference to it; `auto &` and a pack.
template <class T> int *g1() { static const int cs = 1; return RC<cs>::get(); }
template <class T> int *g2() { static constexpr int c = 2; return RC<c>::get(); }
template <class T> int *g3() { static const S s{1, 2}; return RS<s>::get(); }
template <class T> int *g4() { static const double d = 1.5; return RD<d>::get(); }
template <class T> int *g5() { static constexpr int N = 3; return TC<N>::get(); }
template <class T> int *g6() {
  static constexpr int N = 4;
  TC<N>::get();
  RC<N>::get();
  return TC<N>::get();
}
template <class T> int *g7() { static const int cs = 5; RC<cs>::get(); return TC<cs>::get(); }
template <class T> int *g8() { static constexpr int ca[2] = {1, 2}; return XC<ca>::get(); }
template <class T> int *g9() { static int s; return RA<s>::get(); }
template <class T> int *g10() { static const int cs = 1; return RA<cs>::get(); }
template <class T> int *g11() { static int s, t; return RP<s, t>::get(); }
// A parameter whose type is a reference once the arguments before it are.
template <class T> int *g12() { static int s; return D<int &, s>::get(); }
template <class T> int *g13() { static const int cs = 1; return D<const int &, cs>::get(); }
template <class T> int *g14() { static int s; return DA<(s)>::get(); }
template <class T> int *g15() { static constexpr int N = 7; return D<int, N>::get(); }
template <class T> int *g16() { static int s; return YI<int &, s>::get(); }
template <class T> int *g17() { static const int cs = 1; return YI<const int &, cs>::get(); }
template <class T> int *g18() { static int s; return ZR<int, s>::get(); }
template <class T> int *g19() { static const int cs = 2; return ZR<const int, cs>::get(); }
template <class T> int *g20() { static constexpr int N = 3; return YI<int, N>::get(); }
template <class T> int *g21() { static int s; return W<0, s>::get(); }
template <class T> int *g22() { static int s; return TT<box, s>::get(); }
// A class template's static data members.
template <class T> struct C {
  static int m;
  static const S cm;
  static S sm;
  static constexpr int N = 6;
  static int *a() { return X<&m>::get(); }
  static int *b() { return R<m>::get(); }
  static int *c() { return X<&C::m>::get(); }
  static int *d() { return RS<cm>::get(); }
  static int *e() { return RS<C::cm>::get(); }
  static int *f() { return R<sm.a>::get(); }
  static int *g() { return TC<N>::get(); }
  static int *h() { return RC<N>::get(); }
};
template <class T> int C<T>::m;
template <class T> const S C<T>::cm{2, 3};
template <class T> S C<T>::sm;

int *use() {
  f1<int>(); f1<long>(); f2<int>(); f2<long>(); f2v<int>(); f2v<long>();
  f3<int>(); f3<long>(); f4<int>(); f4<long>(); f5<int>(); f5<long>();
  f6<int>(); f6<long>(); f7<int>(); f7<long>(); f8<int>(); f8<long>();
  f9<int>(); f9<long>(); f10<int>(); f10<long>(); f11<int>(); f11<long>();
  f12<int>(); f12<long>(); f13<int>(); f13<long>(); f14<int>(); f14<long>();
  f15<int>(); f15<long>(); f16<int>(); f16<long>(); f17<int>(); f17<long>();
  f18<int>(); f18<long>(); f19<int>(); f19<long>();
  g1<int>(); g1<long>(); g2<int>(); g2<long>(); g3<int>(); g3<long>();
  g4<int>(); g4<long>(); g5<int>(); g5<long>(); g6<int>(); g6<long>();
  g7<int>(); g7<long>(); g8<int>(); g8<long>(); g9<int>(); g9<long>();
  g10<int>(); g10<long>(); g11<int>(); g11<long>(); g12<int>(); g12<long>();
  g13<int>(); g13<long>(); g14<int>(); g14<long>(); g15<int>(); g15<long>();
  g16<int>(); g16<long>(); g17<int>(); g17<long>(); g18<int>(); g18<long>();
  g19<int>(); g19<long>(); g20<int>(); g20<long>(); g21<int>(); g21<long>();
  g22<int>(); g22<long>();
  C<int>::a(); C<long>::a(); C<int>::b(); C<long>::b(); C<int>::c();
  C<long>::c(); C<int>::d(); C<long>::d(); C<int>::e(); C<long>::e();
  C<int>::f(); C<long>::f(); C<int>::g(); C<long>::g(); C<int>::h();
  C<long>::h();
  return h1();
}

// [temp.dep.constexpr]/5, [temp.inst]/14 (WP-5147): the address of a
// templated entity with static storage duration is value-dependent, so a
// type naming a function template's local static (`X<&s>`) or a class
// template's static member is dependent and rebuilt by each
// specialization, which has its own entity. Kiln shared the template
// definition's type with every specialization: `f1<int>` and `f1<long>`
// both called `X<&s>::get` of the definition's `s` (`_ZZ2f1vE1s`). An
// argument naming such an object or function without `&` (a reference
// parameter, an array or function converted to a pointer) is dependent the
// same way (clang's `Declaration` argument with a dependent context).
// Compared with clang 19 and 22 (ir_vs_clang).
template <int *> struct X { static int *get(); };
template <int &> struct R { static int *get(); };
template <class> struct Y { static int *get(); };
template <int> struct Z { static int *get(); };
template <int *P> int *id();
template <int *P> int *vt = P;
template <int &P> int *vtr = &P;
struct S { int a, b; };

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
// A class template's static data member.
template <class T> struct C {
  static int m;
  static int *a() { return X<&m>::get(); }
  static int *b() { return R<m>::get(); }
  static int *c() { return X<&C::m>::get(); }
};
template <class T> int C<T>::m;

int *use() {
  f1<int>(); f1<long>(); f2<int>(); f2<long>(); f2v<int>(); f2v<long>();
  f3<int>(); f3<long>(); f4<int>(); f4<long>(); f5<int>(); f5<long>();
  f6<int>(); f6<long>(); f7<int>(); f7<long>(); f8<int>(); f8<long>();
  f9<int>(); f9<long>(); f10<int>(); f10<long>(); f11<int>(); f11<long>();
  f12<int>(); f12<long>(); f13<int>(); f13<long>(); f14<int>(); f14<long>();
  f15<int>(); f15<long>(); f16<int>(); f16<long>(); f17<int>(); f17<long>();
  f18<int>(); f18<long>(); f19<int>(); f19<long>();
  C<int>::a(); C<long>::a(); C<int>::b(); C<long>::b(); C<int>::c();
  C<long>::c();
  return h1();
}

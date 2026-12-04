// Written references for out-of-line member definitions of class templates
// rebuilding through concrete template-ids, base aliases, incomplete nested
// classes, base enums, base member templates, and nested class templates (WP-4222).
//@ written-refs: current-instantiation-member-forms.refs
//@ std: c++20
template<int> struct I { int x; };
template<class X> struct W { using it = X*; static constexpr int V = 3; };
struct A { static constexpr int value = 2; };

namespace pB {
template<class T> struct C {
  using type = int;
  typename W<type>::it f();
  decltype(W<type>::V + T::value) h();
  static typename W<type>::it sm;
};
template<class T> typename W<typename C<T>::type>::it C<T>::f() { return nullptr; }
template<class T> decltype(W<typename C<T>::type>::V + T::value) C<T>::h() { return 0; }
template<class T> typename W<typename C<T>::type>::it C<T>::sm = nullptr;
int run() { C<A> c; c.f(); return c.h() + (C<A>::sm ? 1 : 0); }
}

namespace p3 {
struct NB { struct In { static constexpr int Q = 4; using type = int; }; };
template<class T> struct C : NB { using In2 = NB::In; typename C::In2::type a(); I<C::In2::Q> c(); };
template<class T> typename C<T>::In2::type C<T>::a() { return 0; }
template<class T> I<C<T>::In2::Q> C<T>::c() { return {}; }
int run() { C<int> c; return c.a() + c.c().x; }
}

namespace p2 {
template<class T> struct C { struct In; typename C::In::type a(); I<C::In::Q> c(); static typename C::In::type s; };
template<class T> struct C<T>::In { static constexpr int Q = 4; using type = int; };
template<class T> typename C<T>::In::type C<T>::a() { return 0; }
template<class T> I<C<T>::In::Q> C<T>::c() { return {}; }
template<class T> typename C<T>::In::type C<T>::s = 1;
int run() { C<int> c; return c.a() + c.c().x + C<int>::s; }
}

namespace p8 {
struct NB { enum E { e1 = 1 }; enum class F { f1 }; };
template<class T> struct C : NB { typename C::E a(); I<C::e1> c(); typename C::F b(); I<C::E::e1> d(); };
template<class T> typename C<T>::E C<T>::a() { return e1; }
template<class T> I<C<T>::e1> C<T>::c() { return {}; }
template<class T> typename C<T>::F C<T>::b() { return F::f1; }
template<class T> I<C<T>::E::e1> C<T>::d() { return {}; }
int run() { C<int> c; return c.a() + c.c().x + (int)c.b() + c.d().x; }
}

namespace p13 {
struct NB { template<class U> struct Tm { using type = U; static constexpr int Q = 1; }; template<class U> static constexpr int vt = 2; };
template<class T> struct C : NB {
  typename C::template Tm<int>::type a(); I<C::template vt<int>> b(); I<C::template Tm<int>::Q> c();
};
template<class T> typename C<T>::template Tm<int>::type C<T>::a() { return 0; }
template<class T> I<C<T>::template vt<int>> C<T>::b() { return {}; }
template<class T> I<C<T>::template Tm<int>::Q> C<T>::c() { return {}; }
int run() { C<int> c; return c.a() + c.b().x + c.c().x; }
}

namespace p16 {
struct NB { struct In { static constexpr int Q = 4; using type = int; }; };
template<class T> struct O {
  template<class U> struct C : NB { struct Own { using type = int; }; typename C::In::type a(); typename C::Own::type b(); };
};
template<class T> template<class U> typename O<T>::template C<U>::In::type O<T>::C<U>::a() { return 0; }
template<class T> template<class U> typename O<T>::template C<U>::Own::type O<T>::C<U>::b() { return 0; }
int run() { O<int>::C<long> c; return c.a() + c.b(); }
}

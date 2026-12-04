// [temp.dep.type]/1, /6, [temp.mem.func], [temp.mem.class], [temp.over.link]/5:
// out-of-line member definitions of class templates whose leading return,
// parameter, or static-member types rebuild through concrete template-ids over
// current-instantiation members, aliases of non-dependent base members,
// forward-declared/unentered dependent nested classes, base and member
// enumerations, base member templates, and nested class templates (WP-4222).
//@ expect: run
//@ std: c++20
//@ strict-diags

template<int N> struct I { int x = N; };
template<class X> struct W {
  using it = X*;
  static constexpr int V = 3;
  template<class Y> struct M { using mit = Y*; static constexpr int MV = 5; };
};

// 1. Concrete template-id over current-instantiation member type (pB + variants).
namespace pB {
struct A { static constexpr int value = 2; };
template<class T> struct C {
  using type = int;
  typename W<type>::it f();
  decltype(W<type>::V + T::value) h();
  static typename W<type>::it sm;
  I<W<type>::V> iv();
  typename W<type>::template M<type>::mit mt();
  I<W<type>::template M<type>::MV> mv();
  template<class U> typename W<type>::it mfn(U);
};
template<class T> typename W<typename C<T>::type>::it C<T>::f() { return nullptr; }
template<class T> decltype(W<typename C<T>::type>::V + T::value) C<T>::h() { return 5; }
template<class T> typename W<typename C<T>::type>::it C<T>::sm = nullptr;
template<class T> I<W<typename C<T>::type>::V> C<T>::iv() { return {}; }
template<class T>
typename W<typename C<T>::type>::template M<typename C<T>::type>::mit C<T>::mt() {
  return nullptr;
}
template<class T>
I<W<typename C<T>::type>::template M<typename C<T>::type>::MV> C<T>::mv() {
  return {};
}
template<class T> template<class U>
typename W<typename C<T>::type>::it C<T>::mfn(U) {
  return nullptr;
}
int run() {
  C<A> c;
  return (c.f() ? 1 : 0) + c.h() + (C<A>::sm ? 1 : 0) + c.iv().x
       + (c.mt() ? 1 : 0) + c.mv().x + (c.mfn(1) ? 1 : 0);
}
} // namespace pB

// 2. Alias of a non-dependent base member (p3 + chained alias & Self alias).
namespace p3 {
struct NB { struct In { static constexpr int Q = 4; using type = int; }; };
template<class T> struct C : NB {
  using In2 = NB::In;
  using In3 = In2;
  using Self = C;
  typename C::In2::type a();
  I<C::In2::Q> c();
  static typename C::In3::type s;
  typename Self::In3::type d();
};
template<class T> typename C<T>::In2::type C<T>::a() { return 1; }
template<class T> I<C<T>::In2::Q> C<T>::c() { return {}; }
template<class T> typename C<T>::In3::type C<T>::s = 2;
template<class T> typename C<T>::Self::In3::type C<T>::d() { return 3; }
int run() { C<int> c; return c.a() + c.c().x + C<int>::s + c.d(); }
} // namespace p3

// 3. Dependent nested class incomplete at in-class decl (p2 + late/param/overload).
namespace p2 {
template<class T> struct C {
  struct In;
  typename C::In::type a();
  I<C::In::Q> c();
  static typename C::In::type s;
  int p(typename C::In::type);
  int p(int);
};
template<class T> struct C<T>::In { static constexpr int Q = 4; using type = long; };
template<class T> typename C<T>::In::type C<T>::a() { return 1; }
template<class T> I<C<T>::In::Q> C<T>::c() { return {}; }
template<class T> typename C<T>::In::type C<T>::s = 2;
template<class T> int C<T>::p(typename C<T>::In::type x) { return (int)x + 10; }
template<class T> int C<T>::p(int x) { return x + 20; }

template<class T> struct Late {
  struct In;
  typename Late::In::type a();
  I<Late::In::Q> c();
  struct In { static constexpr int Q = 6; using type = int; };
};
template<class T> typename Late<T>::In::type Late<T>::a() { return 2; }
template<class T> I<Late<T>::In::Q> Late<T>::c() { return {}; }

int run() {
  C<int> c;
  Late<int> l;
  return (int)c.a() + c.c().x + (int)C<int>::s + c.p(1L) + c.p(1) + l.a() + l.c().x;
}
} // namespace p2

// 4. Base member enum & own/opaque member enums (p8 + variants).
namespace p8 {
struct NB { enum E { e1 = 1 }; enum class F { f1 = 2 }; };
template<class T> struct C : NB {
  typename C::E a();
  I<C::e1> c();
  typename C::F b();
  I<C::E::e1> d();
  I<(int)C::F::f1> e();
};
template<class T> typename C<T>::E C<T>::a() { return e1; }
template<class T> I<C<T>::e1> C<T>::c() { return {}; }
template<class T> typename C<T>::F C<T>::b() { return F::f1; }
template<class T> I<C<T>::E::e1> C<T>::d() { return {}; }
template<class T> I<(int)C<T>::F::f1> C<T>::e() { return {}; }

template<class T> struct OwnEnum {
  enum E { e1 = 3 };
  enum class Opaque : int;
  I<OwnEnum::E::e1> a();
  I<(int)OwnEnum::Opaque::o1> b();
};
template<class T> enum class OwnEnum<T>::Opaque : int { o1 = 4 };
template<class T> I<OwnEnum<T>::E::e1> OwnEnum<T>::a() { return {}; }
template<class T> I<(int)OwnEnum<T>::Opaque::o1> OwnEnum<T>::b() { return {}; }

int run() {
  C<int> c;
  OwnEnum<int> o;
  return c.a() + c.c().x + (int)c.b() + c.d().x + c.e().x + o.a().x + o.b().x;
}
} // namespace p8

// 5. Base member templates (p13 + CI arg, dependent arg, base alias template).
namespace p13 {
struct NB {
  template<class U> struct Tm { using type = U; static constexpr int Q = 1; };
  template<class U> static constexpr int vt = 2;
  template<class U> using At = W<U>;
};
template<class T> struct C : NB {
  using type = int;
  typename C::template Tm<int>::type a();
  I<C::template vt<int>> b();
  I<C::template Tm<int>::Q> c();
  typename C::template Tm<type>::type d();
  typename C::template Tm<T>::type e();
  I<C::template Tm<T>::Q> f();
  typename C::template At<int>::it g();
};
template<class T> typename C<T>::template Tm<int>::type C<T>::a() { return 1; }
template<class T> I<C<T>::template vt<int>> C<T>::b() { return {}; }
template<class T> I<C<T>::template Tm<int>::Q> C<T>::c() { return {}; }
template<class T> typename C<T>::template Tm<typename C<T>::type>::type C<T>::d() { return 2; }
template<class T> typename C<T>::template Tm<T>::type C<T>::e() { return 3; }
template<class T> I<C<T>::template Tm<T>::Q> C<T>::f() { return {}; }
template<class T> typename C<T>::template At<int>::it C<T>::g() { return nullptr; }
int run() {
  C<int> c;
  return c.a() + c.b().x + c.c().x + c.d() + c.e() + c.f().x + (c.g() ? 1 : 0);
}
} // namespace p13

// 6. Nested class template O<T>::C<U> (p16 + direct, expr, static, partial, 3-level).
namespace p16 {
struct NB { struct In { static constexpr int Q = 4; using type = int; }; };
template<class T> struct O {
  template<class U> struct C : NB {
    using own_type = int;
    struct Own { static constexpr int Q = 5; using type = int; };
    typename C::In::type a();
    typename C::Own::type b();
    own_type direct();
    I<C::In::Q> expr_nb();
    I<C::Own::Q> expr_own();
    static typename C::In::type s1;
    static typename C::Own::type s2;
  };
  template<class U> struct C<U*> : NB {
    typename C::In::type a();
  };
};
template<class T> template<class U>
typename O<T>::template C<U>::In::type O<T>::C<U>::a() { return 1; }
template<class T> template<class U>
typename O<T>::template C<U>::Own::type O<T>::C<U>::b() { return 2; }
template<class T> template<class U>
typename O<T>::template C<U>::own_type O<T>::C<U>::direct() { return 3; }
template<class T> template<class U>
I<O<T>::template C<U>::In::Q> O<T>::C<U>::expr_nb() { return {}; }
template<class T> template<class U>
I<O<T>::template C<U>::Own::Q> O<T>::C<U>::expr_own() { return {}; }
template<class T> template<class U>
typename O<T>::template C<U>::In::type O<T>::C<U>::s1 = 6;
template<class T> template<class U>
typename O<T>::template C<U>::Own::type O<T>::C<U>::s2 = 7;
template<class T> template<class U>
typename O<T>::template C<U*>::In::type O<T>::C<U*>::a() { return 8; }

template<class T> struct L1 {
  template<class U> struct L2 {
    template<class V> struct L3 : NB {
      typename L3::In::type f();
    };
  };
};
template<class T> template<class U> template<class V>
typename L1<T>::template L2<U>::template L3<V>::In::type L1<T>::L2<U>::L3<V>::f() {
  return 9;
}

int run() {
  O<int>::C<long> c;
  O<int>::C<long*> cp;
  L1<int>::L2<long>::L3<char> l3;
  return c.a() + c.b() + c.direct() + c.expr_nb().x + c.expr_own().x
       + O<int>::C<long>::s1 + O<int>::C<long>::s2 + cp.a() + l3.f();
}
} // namespace p16

int main() {
  if (pB::run() != 13) return 1;
  if (p3::run() != 10) return 2;
  if (p2::run() != 47) return 3;
  if (p8::run() != 14) return 4;
  if (p13::run() != 10) return 5;
  if (p16::run() != 45) return 6;
  return 0;
}

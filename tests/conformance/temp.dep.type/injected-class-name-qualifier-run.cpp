// [temp.local]/1, [temp.dep.type]/6: injected-class-name qualifiers (`C::`)
// vs explicit template-id qualifiers (`C<T>::`) in trailing requires-clauses,
// leading/trailing decltype return types, noexcept specifications, dependent
// base member access (`C::value`, `C::template M<T>::v`), nested tags
// (`C::In::Q`, `C::E::e1`, `typename C::In::type`), nested templates,
// multi-parameter templates and partial specializations (WP-4303).
//@ expect: run
//@ strict-diags
//@ args: -std=c++20
//@ stdout: 21 30 36 10 3
extern "C" int printf(const char*, ...);

struct B {
  static constexpr int value = 4;
  using type = int;
  template <class X> struct M {
    static constexpr int v = 7;
    using mtype = X;
  };
};

template <class T> struct C : T {
  struct In {
    static constexpr int Q = 4;
    using type = int;
  };
  enum E { e1 = 1 };

  int h1() requires (In::Q == 4) { return 1; }
  int h2() requires (C::In::Q == 4) { return 2; }
  int h3() requires (C<T>::In::Q == 4) { return 3; }
  int h4() requires (C::E::e1 == 1) { return 4; }
  int h5() requires (C::value == 4) { return 5; }
  int h6() requires (T::value == 4) { return 6; }

  int h4b() requires (C<T>::E::e1 == 1) { return 1; }
  int h5b() requires (C<T>::value == 4) { return 2; }
  int h7() requires (C::template M<T>::v == 7) { return 3; }
  int h8() requires (C<T>::template M<T>::v == 7) { return 4; }

  decltype(C::value) d1() { return 1; }
  auto d2() -> decltype(C<T>::value) { return 2; }
  decltype(C::In::Q) d3() { return 3; }
  auto d4() -> decltype(C::E::e1) { return e1; }
  int n1() noexcept(C::value == 4) { return noexcept(C::value == 4) ? 2 : 0; }
  int n2() noexcept(C::In::Q == 4) { return noexcept(C::In::Q == 4) ? 2 : 0; }
  typename C::In::type ty1(typename C::type x) { return x; }
  template <class U> decltype(C::template M<U>::v) d5(U) { return 4; }
  template <class U> decltype(C<T>::template M<U>::v) d6(U) { return 5; }

  decltype(C::value) re1();
  int re2() noexcept(C::value == 4);
};

template <class T> decltype(C<T>::value) C<T>::re1() { return 0; }
template <class T> int C<T>::re2() noexcept(C<T>::value == 4) { return 0; }

template <class U> struct Outer {
  struct OIn {
    static constexpr int oq = 2;
  };
  template <class V> struct Inner : V {
    struct IIn {
      static constexpr int iq = 4;
    };
    int f1() requires (Outer::OIn::oq == 2) { return 1; }
    int f2() requires (Outer<U>::OIn::oq == 2) { return 2; }
    int f3() requires (Inner::IIn::iq == 4) { return 3; }
    int f4() requires (Inner<V>::IIn::iq == 4) { return 4; }
    int f5() requires (Inner::value == 4) { return 5; }
    int f6() requires (Inner<V>::value == 4) { return 6; }
    int f7() requires (Outer::template Inner<V>::value == 4) { return 7; }
    int f8() requires (Outer<U>::template Inner<V>::value == 4) { return 8; }
  };
};

template <class T, class U> struct Pair : T {
  struct In {
    static constexpr int Q = 4;
  };
  int p1() requires (Pair::value == 4) { return 1; }
  int p2() requires (Pair<T, U>::value == 4) { return 2; }
  int p3() requires (Pair::In::Q == 4) { return 3; }
  int p4() requires (Pair<T, U>::In::Q == 4) { return 4; }
};

template <class T> struct Part;
template <class T> struct Part<T*> : T {
  int k1() requires (Part::value == 4) { return 1; }
  int k2() requires (Part<T*>::value == 4) { return 2; }
};

int main() {
  C<B> c;
  int a = c.h1() + c.h2() + c.h3() + c.h4() + c.h5() + c.h6();
  int b = c.h4b() + c.h5b() + c.h7() + c.h8() + c.d1() + c.d2() + c.d3() +
          static_cast<int>(c.d4()) + c.n1() + c.n2() + c.ty1(0) + c.d5(0) + c.d6(0) +
          c.re1() + c.re2();
  Outer<int>::Inner<B> oi;
  int o = oi.f1() + oi.f2() + oi.f3() + oi.f4() + oi.f5() + oi.f6() + oi.f7() + oi.f8();
  Pair<B, int> p;
  int pr = p.p1() + p.p2() + p.p3() + p.p4();
  Part<B*> pt;
  int pk = pt.k1() + pt.k2();
  printf("%d %d %d %d %d\n", a, b, o, pr, pk);
  return 0;
}

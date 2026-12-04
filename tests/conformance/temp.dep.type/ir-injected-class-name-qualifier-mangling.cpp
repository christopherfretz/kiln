// [temp.local]/1, [temp.dep.type]/6, Itanium C++ ABI 5.1.5: an
// injected-class-name qualifier `C::` mangles as the bare `1C` while a
// written `C<T>::` keeps `1CIT_E`, in trailing requires-clauses, nested
// tags (`C::In::Q`, `C::E::e1`), dependent-base members (`C::value`,
// `C::template M<T>::v`), decltype return types, noexcept specifications,
// nested templates and multi-parameter templates (WP-4303).
//@ expect: ir
//@ args: -std=c++20 -ftrivial-auto-var-init=uninitialized
struct B {
  static constexpr int value = 4;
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
  int h4b() requires (C<T>::E::e1 == 1) { return 4; }
  int h5() requires (C::value == 4) { return 5; }
  int h5b() requires (C<T>::value == 4) { return 5; }
  int h6() requires (T::value == 4) { return 6; }
  int h7() requires (C::template M<T>::v == 7) { return 7; }
  int h8() requires (C<T>::template M<T>::v == 7) { return 8; }

  template <class U> decltype(C::value + U{}) d1(U) { return 1; }
  template <class U> auto d2(U) -> decltype(C<T>::In::Q + U{}) { return 2; }
  template <class U> decltype(C::template M<U>::v) d3(U) { return 3; }
  template <class U> decltype(C<T>::template M<U>::v) d4(U) { return 4; }
  template <class U> void nx1(U, void (*)() noexcept(C::value == sizeof(U))) {}
  template <class U> void nx2(U, void (*)() noexcept(C::template M<U>::v == 7)) {}
  template <class U> typename C::In::type ty1(typename C::template M<U>::mtype) { return 0; }
};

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

int use() {
  C<B> c;
  int r = c.h1() + c.h2() + c.h3() + c.h4() + c.h4b() + c.h5() + c.h5b() + c.h6() + c.h7() + c.h8();
  r += c.d1(0) + c.d2(0) + c.d3(0) + c.d4(0) + c.ty1<int>(0);
  c.nx1(0, nullptr);
  c.nx2(0, nullptr);
  Outer<int>::Inner<B> oi;
  r += oi.f1() + oi.f2() + oi.f3() + oi.f4() + oi.f5() + oi.f6() + oi.f7() + oi.f8();
  Pair<B, int> p;
  r += p.p1() + p.p2() + p.p3() + p.p4();
  return r;
}

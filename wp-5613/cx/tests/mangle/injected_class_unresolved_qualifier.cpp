// Mangling differential (spec/abi.md §8.15, WP-4385): an injected-class-name
// written without template arguments as an unresolved qualifier in a
// constraint (`O::template In<int>::Q`) mangles as a simple-id
// (`sr1O2InIiEE1Q`), not the specialization's template arguments
// (`sr1OIT_E2InIiEE1Q`); an explicit template-id (`O<T>::template In<int>::Q`)
// keeps its arguments.

template <class X> concept C = true;
template <class T> struct O {
  template <class V> struct In {
    static constexpr bool Q = true;
    static constexpr bool get() { return true; }
    using Ty = int;
    using TV = V;
    template <class W> struct Deep {
      static constexpr bool R = true;
    };
    template <class U> requires In::Q friend void n1(In, U) {}
    template <class U> requires O<T>::In<V>::Q friend void n2(In, U) {}
    template <class U> requires C<typename In::Ty> friend void n3(In, U) {}
    template <class U> requires C<typename In::TV> friend void n4(In, U) {}
    template <class U> requires O::template In<int>::Q friend void n5(In, U) {}
    template <class U> requires O<T>::template In<int>::Q friend void n6(In, U) {}
    template <class U> requires O::template In<int>::template Deep<char>::R friend void n7(In, U) {}
    template <class U> requires (O::template In<int>::get()) friend void n8(In, U) {}
    template <class U> requires requires { O::template In<int>::Q; } friend void n9(In, U) {}
    template <class U> void m1(U) requires O::template In<int>::Q {}
    template <class U> void m2(U) requires O<T>::template In<int>::Q {}
  };
  template <class U> void om1(U) requires O::template In<int>::Q {}
  template <class U> void om2(U) requires O<T>::template In<int>::Q {}
};

template <class T> struct PS {};
template <class T> struct PS<T*> {
  template <class V> struct In {
    static constexpr bool Q = true;
  };
  template <class U> void m1(U) requires PS::template In<int>::Q {}
  template <class U> void m2(U) requires PS<T*>::template In<int>::Q {}
};

void use() {
  O<int>::In<long> a;
  n1(a, 1);
  n2(a, 1);
  n3(a, 1);
  n4(a, 1);
  n5(a, 1);
  n6(a, 1);
  n7(a, 1);
  n8(a, 1);
  n9(a, 1);
  a.m1(1);
  a.m2(1);
  O<int> o;
  o.om1(1);
  o.om2(1);
  PS<int*> p;
  p.m1(1);
  p.m2(1);
}

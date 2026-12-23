// The templates of member-template-guide-constraint-{pch,module}-run.cpp;
// one deduction here, so that some guides are formed here too.
#ifndef EXPORT
#define EXPORT
#endif
EXPORT struct Y {
  static constexpr int n = 1;
  using x = int;
};
EXPORT struct Z {
  static constexpr int n = 2;
};
EXPORT struct R {
  static constexpr int n = 3;
};
EXPORT struct Fallback {
  static constexpr int n = 9;
};
EXPORT template <class X, class A> concept Gt = (A::n < X::n);
EXPORT template <class O> struct M {
  template <class T> requires(O::n < T::n) struct G {
    static constexpr int k = T::n;
    G(T, O) {}
  };
  template <class T> struct C {
    static constexpr int k = T::n;
    C(...) {}
    C(T, O) requires(O::n < T::n) {}
    template <class U> requires(O::n < T::n && sizeof(U) == 1) C(T, O, U) {}
  };
  C(...) -> C<Fallback>;
  template <Gt<O> T> struct A {
    static constexpr int k = T::n;
    T t;
    O o;
  };
  template <class T> using B = G<T>;
};
EXPORT inline int in_header() {
  M<Y>::G g{Z(), Y()};
  M<Y>::C c{Z(), Y()};
  return g.k + c.k;
}

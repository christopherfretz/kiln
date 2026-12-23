// [over.match.best.general]/2.6 before /2.11: the implicit guide of a
// member class template's constructor, whose requires-clause subsumes the
// written guide's, is the better one: its clause stays the member
// template's as written, with the same atoms as the written guide's.
// `R` is what the written guide deduces. A constructor template beside it.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y {
  static constexpr bool v = true;
};
struct Z {
  static constexpr bool v = false;
};
struct R : Y {
  char d[8];
};
template <class X> concept V = X::v;
template <class X> concept W = V<X> && sizeof(X) == 1;
template <class O> struct M {
  template <class T> struct G {
    static constexpr int k = sizeof(T);
    G(T, O) requires W<T> {}
    G(...) {}
  };
  template <class T> requires V<T> G(T, O) -> G<R>;
  template <class T> struct H {
    static constexpr int k = sizeof(T);
    template <class U> H(T, U) requires W<T> {}
    H(...) {}
  };
  template <class T, class U> requires V<T> H(T, U) -> H<R>;
  template <class T> requires V<T> struct B {
    static constexpr int k = sizeof(T);
    B(T, O) requires W<T> {}
    B(...) {}
  };
  template <class T> requires V<T> B(T, O) -> B<R>;
};
int main() {
  M<Z>::G g{Y(), Z()};
  M<Z>::H h{Y(), 1};
  M<Z>::B b{Y(), Z()};
  return g.k == 1 && h.k == 1 && b.k == 1 ? 0 : 1;
}

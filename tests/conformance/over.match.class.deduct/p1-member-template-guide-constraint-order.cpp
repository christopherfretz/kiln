// [over.match.best.general]/2.5, /2.6 before /2.11: a written guide of a
// member class template and an implicit one are ordered by their
// constraints first; both keep the member template's constraints as
// written, so that their atoms are the same ones. `R` is another class
// than the implicit guide deduces.
//@ std: c++20
//@ expect: run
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
  // The class template's constraint is the stronger one: the implicit
  // guide.
  template <class T> requires(V<T> && sizeof(T) >= 1) struct Cls {
    static constexpr int k = sizeof(T);
    Cls(T, O) {}
    Cls(...) {}
  };
  template <class T> requires V<T> Cls(T, O) -> Cls<R>;
  // The constructor's weaker constraint: the written guide.
  template <class T> struct Ctor {
    static constexpr int k = sizeof(T);
    Ctor(T, O) requires V<T> {}
    Ctor(...) {}
  };
  template <class T> requires W<T> Ctor(T, O) -> Ctor<R>;
  // Equally constrained: the written guide.
  template <class T> struct Same {
    static constexpr int k = sizeof(T);
    Same(T, O) requires V<T> {}
    Same(...) {}
  };
  template <class T> requires V<T> Same(T, O) -> Same<R>;
};
int main() {
  M<Z>::Cls a{Y(), Z()};
  M<Z>::Ctor b{Y(), Z()};
  M<Z>::Same c{Y(), Z()};
  return a.k == 1 && b.k == 8 && c.k == 8 ? 0 : 1;
}

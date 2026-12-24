// [over.match.best.general]/2.5, /2.6 before /2.11: a written guide of a
// member class template and an implicit one are ordered by their
// constraints first. The implicit guide's are the class template's, whose
// atoms are those of the written guide, also where a constraint names the
// enclosing argument or stands on a template parameter. `R` is another
// class than the implicit guide deduces.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
struct R { R(Z) {} char c[8]; };
template <class T> concept A = sizeof(T) != 3;
template <class T> concept B = A<T> && sizeof(T) != 4;
template <class T, class O> concept AO = sizeof(O) != 3 && sizeof(T) != 3;
template <class T, class O> concept BO = AO<T, O> && sizeof(O) != 4;
template <class O> struct M {
  // The class template's constraint is the stronger one: the implicit guide.
  template <class T> requires B<T> struct C1 { static constexpr int k = sizeof(T); C1(T) {} };
  template <class T> requires A<T> C1(T) -> C1<R>;
  template <class T> requires BO<T, O> struct C2 { static constexpr int k = sizeof(T); C2(T) {} };
  template <class T> requires AO<T, O> C2(T) -> C2<R>;
  template <BO<O> T> struct C3 { static constexpr int k = sizeof(T); C3(T) {} };
  template <AO<O> T> C3(T) -> C3<R>;
  // The class template's constraint is the weaker one: the written guide.
  template <class T> requires AO<T, O> struct C4 { static constexpr int k = sizeof(T); C4(T) {} };
  template <class T> requires BO<T, O> C4(T) -> C4<R>;
  template <AO<O> T> struct C5 { static constexpr int k = sizeof(T); C5(T) {} };
  template <BO<O> T> C5(T) -> C5<R>;
  // Equally constrained: the written guide.
  template <class T> requires BO<T, O> struct C6 { static constexpr int k = sizeof(T); C6(T) {} };
  template <class T> requires BO<T, O> C6(T) -> C6<R>;
};
int main() {
  M<Y>::C1 a{Z()};
  M<Y>::C2 b{Z()};
  M<Y>::C3 c{Z()};
  M<Y>::C4 d{Z()};
  M<Y>::C5 e{Z()};
  M<Y>::C6 f{Z()};
  if (a.k != 2 || b.k != 2 || c.k != 2) return 1;
  if (d.k != 8 || e.k != 8) return 2;
  return f.k == 8 ? 0 : 3;
}

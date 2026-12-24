// [over.match.class.deduct]/1.1, [temp.constr.atomic]/3: the constructor's
// trailing requires-clause is invalid for the argument `Y` of the enclosing
// class, so its guide is not viable and the written one is chosen. A
// function template with the same clause is not viable either.
//@ std: c++20
//@ requires: clang>=22
struct Y {};
template <class O> struct M {
  template <class T> struct G { G(T, int) requires(O::v) {} };
  template <class T> struct And { And(T, int) requires(sizeof(T) == 1 && O::v) {} };
  template <class T> struct Tm { template <class U> Tm(T, U) requires(O::v) {} };
  template <class T> struct G<T *> { G(T, int); int n; };
  template <class T> struct And<T *> { And(T, int); int n; };
  template <class T> struct Tm<T *> { Tm(T, int); int n; };
  template <class T> G(T, long) -> G<T *>;
  template <class T> And(T, long) -> And<T *>;
  template <class T> Tm(T, long) -> Tm<T *>;
  template <class T> static int f(T, int) requires(O::v);
  static char f(...);
};
template <class T> concept K = requires(T t) { M<Y>::G(t, 1).n; };
template <class T> concept KAnd = requires(T t) { M<Y>::And(t, 1).n; };
template <class T> concept KTm = requires(T t) { M<Y>::Tm(t, 1).n; };
static_assert(K<int> && KAnd<int> && KTm<int>);
static_assert(sizeof(M<Y>::f(1, 1)) == 1);

M<Y>::G g(1, 1);
int n = g.n;

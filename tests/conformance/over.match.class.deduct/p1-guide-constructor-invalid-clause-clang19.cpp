// clang 19 forms the implicit guide without the constructor's trailing
// requires-clause: the guide is viable and better than the written one, the
// constructor is not viable. kiln follows it at level 19 only for a clause
// that the argument `Y` of the enclosing class makes invalid (WP-5676). A
// function template with the same clause is not viable at any level.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ diag: 39:9 error "no matching constructor for initialization of 'M<Y>::G<int>'"
struct Y {};
template <class O> struct M {
  template <class T> struct G { G(T, int) requires(O::v) {} };
  template <class T> struct And { And(T, int) requires(sizeof(T) == 1 && O::v) {} };
  template <class T> struct Tm { template <class U> Tm(T, U) requires(O::v) {} };
  // The clause in the head stays: not satisfied, no guide.
  template <class T> struct Hd {
    template <class U> requires(sizeof(U) == 99) Hd(T, U) requires(O::v) {}
  };
  template <class T> struct G<T *> { G(T, int); int n; };
  template <class T> struct And<T *> { And(T, int); int n; };
  template <class T> struct Tm<T *> { Tm(T, int); int n; };
  template <class T> struct Hd<T *> { Hd(T, int); int n; };
  template <class T> G(T, long) -> G<T *>;
  template <class T> And(T, long) -> And<T *>;
  template <class T> Tm(T, long) -> Tm<T *>;
  template <class T> Hd(T, long) -> Hd<T *>;
  template <class T> using A = G<T>;
  template <class T> static int f(T, int) requires(O::v);
  static char f(...);
};
template <class T> concept K = requires(T t) { M<Y>::G(t, 1).n; };
template <class T> concept KAnd = requires(T t) { M<Y>::And(t, 1).n; };
template <class T> concept KTm = requires(T t) { M<Y>::Tm(t, 1).n; };
template <class T> concept KHd = requires(T t) { M<Y>::Hd(t, 1).n; };
template <class T> concept KA = requires(T t) { M<Y>::A(t, 1).n; };
static_assert(!K<int> && !KAnd<int> && !KTm<int> && !KA<int> && KHd<int>);
static_assert(sizeof(M<Y>::f(1, 1)) == 1);

M<Y>::G g(1, 1);

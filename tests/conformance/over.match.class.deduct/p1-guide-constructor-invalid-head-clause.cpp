// The clause of p1-guide-constructor-invalid-clause.cpp in the head of a
// constructor template: the guide is not viable at level 19 either, since
// clang 19 keeps this clause.
//@ std: c++20
struct Y {};
template <class O> struct M {
  template <class T> struct G { template <class U> requires(O::v) G(T, U) {} };
  template <class T> struct G<T *> { G(T, int); int n; };
  template <class T> G(T, long) -> G<T *>;
};
template <class T> concept K = requires(T t) { M<Y>::G(t, 1).n; };
static_assert(K<int>);
M<Y>::G g(1, 1);
int n = g.n;

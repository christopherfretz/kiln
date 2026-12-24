// EDIT: -DFLIP takes the definition from the partial specialization uf<A *>. The answer of K<C> changes, and with it X.
template <class F> struct uf;
#ifndef FLIP
template <class A> struct uf<A *> { int x; };
#else
template <class A> struct uf<A *>;
#endif
using C = uf<int *>;
template <class T> concept K = requires(T *p) { sizeof(*p); typename uf<T>; };
extern char X[K<C> ? 1 : 2];
static_assert(sizeof(X) == EXPECT);

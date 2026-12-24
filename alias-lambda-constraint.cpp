struct S { int x; };
template <class P> concept C = requires(P p) { p->x; };
template<class T> using al = decltype([](T *p) requires C<T *> { return 1; }((T *)nullptr));
al<S> a0; al<S> a1;

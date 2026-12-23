struct S { int x; }; struct Q { int x; }; template <class P> concept C = requires(P p) { p->x; };
template<class T> struct M { M(T *) requires ([]<class X>(X p) requires C<X> && C<T *> { return 1; }((T *)nullptr) == 1) {} };
M u2((Q *)nullptr);
M u1((S *)nullptr);

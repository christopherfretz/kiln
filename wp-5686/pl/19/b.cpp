struct S { int x; }; struct Q { int x; }; struct R { int x; }; template <class P> concept C = requires(P p) { p->x; };
template<class T> using I = int;
template<class T> int d(T *) { if constexpr ([]<class X>(X p) requires C<X> && C<T *> { return 1; }((T *)nullptr) == 1) return 1; return 2; }
int u2 = d((Q *)nullptr);int u3 = d((Q *)nullptr);int u4 = d((R *)nullptr);
int u1 = d((S *)nullptr);

struct S { int x; }; struct Q { int x; }; struct R { int x; }; template <class P> concept C = requires(P p) { p->x; };
template<class T> using I = int;
template<class T, int = 1> struct M {}; template<class T> struct M<T, [](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)> { int z; };
M<S> u1;

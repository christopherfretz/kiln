struct S { int x; }; struct Q { int x; }; struct R { int x; }; template <class P> concept C = requires(P p) { p->x; };
template<class T> using I = int;
template<class T, decltype([](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)) V = 1> constexpr int d(int) { return 1; }
constexpr int u1 = d<S>(0);

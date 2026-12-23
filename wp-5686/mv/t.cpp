struct S { int x; }; struct Q { int x; }; template<class P> concept C = requires(P p) { p->x; }; template<class P> concept D = requires(P p) { p.x; };
template<class T> int f(T) { return [](const D auto &p) { return p.x; }(T{}); }
int v1 = f(Q{}); int v2 = f(Q{});
int v0 = f(S{});

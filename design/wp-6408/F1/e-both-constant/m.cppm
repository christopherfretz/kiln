export module m;
export template <class T> constexpr int sz(T *t) { return sizeof(g(*t)); }
export template <class T> int outer(T &t) { return sz(&t); }
export struct E;
export E &mk();
export int in();
module :private;
struct E { friend char g(E &) { return 1; } int v = 0; } e;
E &mk() { return e; }
int in() { return outer(e); }

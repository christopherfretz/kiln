export module m;
export template <class T> auto call(T &t) { return g(t); }
export template <class T> int outer(T &t) { return call(t); }
export struct E;
export E &mk();
export int in();
module :private;
struct E { friend int g(E &) { return 1; } int v = 0; } e;
E &mk() { return e; }
int in() { return outer(e); }

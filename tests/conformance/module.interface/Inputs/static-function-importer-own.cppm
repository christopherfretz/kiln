export module sfio;
export template <class T> int call(T &t) { return g(t); }
export struct E { int v = 0; };
static int g(E &) { return 1; }
export int in();
int in() { E e; return call(e); }

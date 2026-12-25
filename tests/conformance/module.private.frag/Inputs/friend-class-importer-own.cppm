export module pvfw;
export template <class T> int call(T &t) { return g(t); }

export struct Hidden;
export Hidden &hidden();
export int in_hidden();

export struct Redeclared;
int g(Redeclared &);
export Redeclared &redeclared();
export int in_redeclared();

module :private;
struct Hidden { friend int g(Hidden &) { return 1; } int v = 0; } h;
Hidden &hidden() { return h; }
int in_hidden() { return call(h); }

struct Redeclared { friend int g(Redeclared &); int v = 0; } r;
int g(Redeclared &) { return 2; }
Redeclared &redeclared() { return r; }
int in_redeclared() { return call(r); }

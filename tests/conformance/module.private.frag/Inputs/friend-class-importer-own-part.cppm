export module pvfp:part;
export template <class T> int call(T &t) { return g(t); }
export struct Hidden;
export Hidden &hidden();
export int in_hidden();

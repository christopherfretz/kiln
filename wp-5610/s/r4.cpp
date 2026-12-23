struct I;
struct N { int v; template <class T> I operator==(T*) const { return {}; } };
struct M { int v; };
bool f(M m, N n) { return m == n; }

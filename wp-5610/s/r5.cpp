struct I;
struct M { int v; };
template <class T> I operator==(const T&, char*) { return {}; }
bool f(M m) { return 1 == m; }
bool g(M m) { return m != 1; }
bool h(M m) { return 1 != m; }

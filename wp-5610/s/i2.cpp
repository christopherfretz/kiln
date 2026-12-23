struct M { int v; };
struct N { int v; };
template <class T> Undef operator==(const T&, const N&);
bool f(M a, N b) { return b == a; }
bool g(M a, N b) { return a != b; }

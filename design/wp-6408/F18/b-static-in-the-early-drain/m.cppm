export module m;
export struct E {};
struct Any { template <class T> Any(T &) {} };
static int g(int *) { return 2; }
int g(Any) { return 1; }
template <class T> int f(T &t) { return g(t); }
export inline int in() { E e; return f(e); }
module :private;
struct Z { friend int zz(Z &) { return 1; } };

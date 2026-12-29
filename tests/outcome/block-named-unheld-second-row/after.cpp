constexpr auto q(int (*p)() = [] { return 2; }) { return p; }
template<int (*P)()> int t() { return P(); }
template<class T> int h(T x) { return x(); }
int g(int x = h([] { return 3; })) { return x; }
int f() { return g() + t<q()>(); }

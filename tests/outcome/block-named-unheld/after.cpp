constexpr auto g(int (*p)() = [] { return 2; }) { return p; }
template<int (*P)()> int t() { return P(); }
int f() { return t<g()>(); }

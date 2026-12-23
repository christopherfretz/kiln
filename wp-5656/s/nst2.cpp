struct P { virtual ~P(); }; P &g(int); void use(P &);
void f(int n) { [=](auto) { return [&](auto) { use(g(n)); }(0); }(0); }

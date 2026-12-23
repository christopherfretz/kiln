struct P { virtual ~P(); }; P &g(int);
void a(int n) { [=] { (void)sizeof(g(n)); }(); }

void g(int v = [] { return 2; }(), int line = __builtin_LINE()) {}
void f1() { g(); }
void f2() { g(); }

struct P { virtual int v(); };
struct C : P { P m; void f(); };
void u(C &c) { (void)c.m; }

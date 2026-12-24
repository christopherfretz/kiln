extern int v;
auto l = [] { __attribute__((section("S"))) extern int v; return v; };
int v = 1;

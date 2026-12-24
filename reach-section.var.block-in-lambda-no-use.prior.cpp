extern int v;
auto l = [] { __attribute__((section("S"))) extern int v; };
int v = 1;

int v = 1;
auto l = [] { __attribute__((section("S"))) extern int v; return v; };

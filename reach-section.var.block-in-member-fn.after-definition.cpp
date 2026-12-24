int v = 1;
struct M { int u() { __attribute__((section("S"))) extern int v; return v; } };

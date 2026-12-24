extern int v;
struct M { int u() { __attribute__((section("S"))) extern int v; return v; } };
int v = 1;

extern int v;
struct M { void u() { __attribute__((section("S"))) extern int v; } };
int v = 1;

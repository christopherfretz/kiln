int v = 1;
struct M { void u() { __attribute__((section("S"))) extern int v; } };

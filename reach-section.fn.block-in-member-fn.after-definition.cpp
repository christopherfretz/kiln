int f() { return 1; }
struct M { int u() { __attribute__((section("S"))) int f(); return f(); } };

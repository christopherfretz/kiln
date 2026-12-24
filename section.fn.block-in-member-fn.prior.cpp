int f();
struct M { int u() { __attribute__((section("S"))) int f(); return f(); } };
int f() { return 1; }

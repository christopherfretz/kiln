int f();
struct M { void u() { __attribute__((section("S"))) int f(); } };
int f() { return 1; }

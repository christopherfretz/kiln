int f() { return 1; }
struct M { void u() { __attribute__((section("S"))) int f(); } };

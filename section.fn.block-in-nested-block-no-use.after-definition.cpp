int f() { return 1; }
void u() { { __attribute__((section("S"))) int f(); } }

int f();
auto l = [] { __attribute__((section("S"))) int f(); return f(); };
int f() { return 1; }

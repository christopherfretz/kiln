int f() { return 1; }
auto l = [] { __attribute__((section("S"))) int f(); return f(); };

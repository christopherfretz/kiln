int f();
struct C { __attribute__((section("S"))) friend int f(); };
int f() { return 1; }

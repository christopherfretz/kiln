int f();
struct M { int u() { __attribute__((weak)) int f(); return f(); } };
int f() { return 1; }

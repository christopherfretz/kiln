int f() { return 1; }
struct M { int u() { __attribute__((weak)) int f(); return f(); } };

int f();
struct M { void u() { __attribute__((weak)) int f(); } };
int f() { return 1; }

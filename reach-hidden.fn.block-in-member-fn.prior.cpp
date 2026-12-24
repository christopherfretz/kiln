int f();
struct M { int u() { __attribute__((visibility("hidden"))) int f(); return f(); } };
int f() { return 1; }

int f();
struct C { __attribute__((visibility("hidden"))) friend int f(); };
int f() { return 1; }

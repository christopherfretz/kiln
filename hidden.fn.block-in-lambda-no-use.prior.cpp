int f();
auto l = [] { __attribute__((visibility("hidden"))) int f(); };
int f() { return 1; }

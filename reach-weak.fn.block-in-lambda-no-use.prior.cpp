int f();
auto l = [] { __attribute__((weak)) int f(); };
int f() { return 1; }

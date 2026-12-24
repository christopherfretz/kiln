int f();
auto l = [] { __attribute__((weak)) int f(); return f(); };
int f() { return 1; }

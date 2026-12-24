int f() { return 1; }
auto l = [] { __attribute__((weak)) int f(); return f(); };

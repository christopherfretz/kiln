int f() { return 1; }
auto l = [] { __attribute__((visibility("hidden"))) int f(); return f(); };

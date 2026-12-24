int f() { return 1; }
auto l = [] { int f() __asm__("L"); return f(); };

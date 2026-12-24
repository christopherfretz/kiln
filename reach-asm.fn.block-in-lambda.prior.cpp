int f();
auto l = [] { int f() __asm__("L"); return f(); };
int f() { return 1; }

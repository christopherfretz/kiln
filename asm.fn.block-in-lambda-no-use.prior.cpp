int f();
auto l = [] { int f() __asm__("L"); };
int f() { return 1; }

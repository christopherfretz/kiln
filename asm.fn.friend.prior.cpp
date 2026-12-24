int f();
struct C { friend int f() __asm__("L"); };
int f() { return 1; }

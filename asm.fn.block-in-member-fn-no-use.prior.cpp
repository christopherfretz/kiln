int f();
struct M { void u() { int f() __asm__("L"); } };
int f() { return 1; }

int v = 1;
struct M { int u() { extern int v __asm__("L"); return v; } };

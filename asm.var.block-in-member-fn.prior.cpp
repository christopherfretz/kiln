extern int v;
struct M { int u() { extern int v __asm__("L"); return v; } };
int v = 1;

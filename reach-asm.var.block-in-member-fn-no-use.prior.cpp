extern int v;
struct M { void u() { extern int v __asm__("L"); } };
int v = 1;

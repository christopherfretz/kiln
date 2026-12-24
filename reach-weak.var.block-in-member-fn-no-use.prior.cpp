extern int v;
struct M { void u() { __attribute__((weak)) extern int v; } };
int v = 1;

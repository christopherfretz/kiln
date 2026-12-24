extern int v;
struct M { int u() { __attribute__((weak)) extern int v; return v; } };
int v = 1;

int v = 1;
struct M { int u() { __attribute__((weak)) extern int v; return v; } };

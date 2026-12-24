extern int v;
struct M { int u() { __attribute__((visibility("hidden"))) extern int v; return v; } };
int v = 1;

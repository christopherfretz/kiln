int v = 1;
struct M { int u() { __attribute__((visibility("hidden"))) extern int v; return v; } };

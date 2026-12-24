extern int v;
struct M { void u() { __attribute__((visibility("hidden"))) extern int v; } };
int v = 1;

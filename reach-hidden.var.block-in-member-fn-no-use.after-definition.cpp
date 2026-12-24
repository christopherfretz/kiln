int v = 1;
struct M { void u() { __attribute__((visibility("hidden"))) extern int v; } };

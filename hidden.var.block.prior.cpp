extern int v;
int u() { __attribute__((visibility("hidden"))) extern int v; return v; }
int v = 1;

extern int v;
auto l = [] { __attribute__((visibility("hidden"))) extern int v; return v; };
int v = 1;

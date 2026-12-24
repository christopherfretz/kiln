extern int v;
auto l = [] { __attribute__((visibility("hidden"))) extern int v; };
int v = 1;

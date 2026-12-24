extern int v;
auto l = [] { __attribute__((weak)) extern int v; return v; };
int v = 1;

extern int v;
auto l = [] { __attribute__((weak)) extern int v; };
int v = 1;

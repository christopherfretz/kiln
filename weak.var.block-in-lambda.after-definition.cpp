int v = 1;
auto l = [] { __attribute__((weak)) extern int v; return v; };

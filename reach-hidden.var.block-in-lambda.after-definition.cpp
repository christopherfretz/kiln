int v = 1;
auto l = [] { __attribute__((visibility("hidden"))) extern int v; return v; };

export module m;
extern "C" int puts(const char *);
export constexpr int late(int x);
export extern "C++" inline const double d = late(4);
export constexpr int late(int x) { return x + 1; }
export constexpr int read = __builtin_constant_p(d) ? 3 : 4;
export extern "C++" inline int w = read == 4 ? late(7) : puts("x");
export extern "C++" inline int u = read == 4 ? puts("y") : late(8);

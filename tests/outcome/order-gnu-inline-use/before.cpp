extern inline __attribute__((gnu_inline, always_inline)) int f() { return 1; }
inline int m() { return f(); }
int g1() { return m(); }
int g2() { return f(); }

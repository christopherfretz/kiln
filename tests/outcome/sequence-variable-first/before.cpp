inline int h() { return 1; }
inline int f() { return h(); }
int g() { return h(); }
int x = f();

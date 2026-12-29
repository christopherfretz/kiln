inline int h() { return 1; }
inline int f() { return h(); }
int x = f();
int g() { return h(); }

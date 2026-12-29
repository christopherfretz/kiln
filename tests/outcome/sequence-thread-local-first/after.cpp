inline int h() { return 1; }
inline int f() { return h(); }
int g() { return h(); }
thread_local int x = f();

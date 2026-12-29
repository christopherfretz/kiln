inline int h() { return 1; }
inline int f() { return h(); }
thread_local int x = f();
int g() { return h(); }

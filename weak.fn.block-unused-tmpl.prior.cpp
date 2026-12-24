int f();
template<class T> int u() { __attribute__((weak)) int f(); return f(); }
int f() { return 1; }

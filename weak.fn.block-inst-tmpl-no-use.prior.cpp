int f();
template<class T> int u() { __attribute__((weak)) int f(); return 0; }
int w = u<int>();
int f() { return 1; }

int f();
template<class T> int u() { __attribute__((visibility("hidden"))) int f(); return f(); }
int w = u<int>();
int f() { return 1; }

int f();
template<class T> int u() { __attribute__((visibility("hidden"))) int f(); return f(); }
int f() { return 1; }

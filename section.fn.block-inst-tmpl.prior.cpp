int f();
template<class T> int u() { __attribute__((section("S"))) int f(); return f(); }
int w = u<int>();
int f() { return 1; }

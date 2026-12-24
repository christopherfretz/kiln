int f();
template<class T> int u() { __attribute__((section("S"))) int f(); return f(); }
int f() { return 1; }

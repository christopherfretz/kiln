int f();
template<class T> int u() { int f() __asm__("L"); return f(); }
int w = u<int>();
int f() { return 1; }

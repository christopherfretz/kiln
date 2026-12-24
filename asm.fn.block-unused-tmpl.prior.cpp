int f();
template<class T> int u() { int f() __asm__("L"); return f(); }
int f() { return 1; }

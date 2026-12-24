int f();
template<class T> int u() { int f() __asm__("L"); return 0; }
int w = u<int>();
int f() { return 1; }

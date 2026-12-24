int f();
template<class T> struct C { friend int f() __asm__("L"); };
int f() { return 1; }

int f();
template<class T> struct C { friend int f() __asm__("L"); };
C<int> c;
int f() { return 1; }

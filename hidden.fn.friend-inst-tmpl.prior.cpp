int f();
template<class T> struct C { __attribute__((visibility("hidden"))) friend int f(); };
C<int> c;
int f() { return 1; }

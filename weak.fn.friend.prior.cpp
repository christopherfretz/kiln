int f();
struct C { __attribute__((weak)) friend int f(); };
int f() { return 1; }

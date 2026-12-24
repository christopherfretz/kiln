void f();
struct Q { friend __attribute__((weak)) void f(); };
void f() {}

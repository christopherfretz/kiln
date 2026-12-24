void f();
struct Q { friend __attribute__((destructor)) void f(); };
void f() {}

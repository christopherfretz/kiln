void f();
struct Q { friend __attribute__((constructor)) void f(); };
void f() {}

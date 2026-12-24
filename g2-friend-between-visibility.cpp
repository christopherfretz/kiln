void f();
struct Q { friend __attribute__((visibility("hidden"))) void f(); };
void f() {}

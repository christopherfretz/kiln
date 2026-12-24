void f();
struct Q { friend __attribute__((section("sec_a"))) void f(); };
void f() {}

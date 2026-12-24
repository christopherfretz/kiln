void f();
void blk() { __attribute__((section("sec_a"))) void f(); }
void f() {}

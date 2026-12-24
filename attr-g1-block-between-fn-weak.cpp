void f();
void blk() { __attribute__((weak)) void f(); }
void f() {}

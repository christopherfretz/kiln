void f();
void blk() { __attribute__((visibility("hidden"))) void f(); }
void f() {}

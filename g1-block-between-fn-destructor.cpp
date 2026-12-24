void f();
void blk() { __attribute__((destructor)) void f(); }
void f() {}

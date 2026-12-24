void f();
void blk() { __attribute__((constructor)) void f(); }
void f() {}

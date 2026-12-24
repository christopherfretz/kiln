void f();
void blk() { void f() __asm__("lab"); }
void f() {}

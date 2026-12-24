void blk() { __attribute__((internal_linkage)) void f(); }
void f() {}
void use() { f(); }

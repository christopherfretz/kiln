int f() asm("T");
int f() { return 1; }
static int w() __attribute__((weakref("T")));
int use() { return &w ? w() : 7; }

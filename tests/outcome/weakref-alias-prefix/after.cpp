extern "C" int real() { return 1; }
int other() asm("\001T") __attribute__((alias("real")));
static int w() __attribute__((weakref("T")));
int use() { return &w ? w() : 7; }

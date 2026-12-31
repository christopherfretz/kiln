extern "C" int real() { return 1; }
extern "C" int T2() __attribute__((alias("real")));
static int w() __attribute__((weakref("T")));
int use() { return &w ? w() : 7; }

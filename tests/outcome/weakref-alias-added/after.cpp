extern "C" int T() __attribute__((alias("real")));
extern "C" int real() { return 1; }
static int w() __attribute__((weakref("T")));
int use() { return w(); }

int data = 1;
extern "C" int T __attribute__((alias("data")));
static int w __attribute__((weakref("T")));
int use() { return &w ? w : 7; }

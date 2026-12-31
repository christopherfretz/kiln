int real() { return 1; }
int ali2() __attribute__((alias("_Z4realv")));
static int w() __attribute__((weakref("_Z3aliv")));
int use() { return &w ? w() : 7; }

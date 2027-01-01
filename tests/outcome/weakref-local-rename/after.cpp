int k() { static int x = 1; return ++x; }
static int w __attribute__((weakref("_ZZ1hvE1x")));
int use() { return &w ? w : 7; }

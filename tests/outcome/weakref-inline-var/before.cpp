namespace lib { inline int data = 1; }
static int w __attribute__((weakref("_ZN3lib4dataE")));
int use() { return &w ? w : 7; }

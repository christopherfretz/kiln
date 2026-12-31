static int w() __attribute__((weakref("_Z1fv")));
int use() { return &w ? w() : 7; }

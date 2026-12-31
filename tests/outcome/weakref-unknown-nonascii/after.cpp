static int w() __attribute__((weakref("café")));
int use() { return &w ? w() : 7; }

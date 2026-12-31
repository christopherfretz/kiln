static int w() __attribute__((weakref("func.resolver")));
int use() { return &w ? w() : 7; }

int real() { return 1; }
extern "C" auto resolver() -> int (*)() { return real; }
extern "C" int T() __attribute__((ifunc("resolver")));
static int w() __attribute__((weakref("T")));
int use() { return &w ? w() : 7; }

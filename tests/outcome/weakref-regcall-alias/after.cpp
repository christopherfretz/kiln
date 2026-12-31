#ifdef __aarch64__
// AArch64 ignores regcall and emits the unprefixed C names.
extern "C" int real() { return 1; }
extern "C" int T() __attribute__((alias("real")));
static int w() __attribute__((weakref("T")));
#else
extern "C" __attribute__((regcall)) int real() { return 1; }
extern "C" __attribute__((regcall)) int T() __attribute__((alias("__regcall3__real")));
static int w() __attribute__((weakref("__regcall3__T")));
#endif
int use() { return &w ? w() : 7; }

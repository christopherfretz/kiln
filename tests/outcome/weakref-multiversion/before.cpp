#ifdef __aarch64__
extern "C" __attribute__((target_version("default"))) int T() { return 1; }
#else
extern "C" __attribute__((target_clones("default","sse4.2"))) int T() { return 1; }
#endif
static int w() __attribute__((weakref("T")));
int use() { return &w ? w() : 7; }

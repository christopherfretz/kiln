namespace N {
extern "C" int c() __attribute__((alias("a")));
}
extern "C" int a() { return 1; }

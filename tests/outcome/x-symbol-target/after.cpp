extern "C" int f() { return 1; }
extern "C" int h() { return 2; }
extern "C" int g() __attribute__((alias("h")));
extern "C" int (*ra())() { return f; }
extern "C" int (*rb())() { return f; }
extern "C" int i() __attribute__((ifunc("rb")));
extern "C" int same() __attribute__((alias("f")));

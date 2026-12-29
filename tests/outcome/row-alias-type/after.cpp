extern "C" void f() {}
extern "C" int y[] __attribute__((alias("f")));

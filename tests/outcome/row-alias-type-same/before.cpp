extern "C" void f() {}
extern "C" char y[] __attribute__((alias("f")));

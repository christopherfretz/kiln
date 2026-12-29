typedef char C;
extern "C" void f() {}
extern "C" C y[] __attribute__((alias("f")));

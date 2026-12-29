extern "C" void f();
extern "C" void used();
void call() { used(); }
extern "C" void f() {}
void mangled() {}

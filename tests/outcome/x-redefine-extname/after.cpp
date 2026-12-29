#pragma redefine_extname f other
#pragma redefine_extname used renamed
extern "C" void f();
extern "C" void used();
void call() { used(); }
extern "C" void f() {}
void mangled() {}
#pragma redefine_extname mangled other

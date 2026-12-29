extern "C" void a() __asm__("x");
extern "C" __attribute__((visibility("hidden"))) void b() __asm__("x");
void g() { a(); }
void h() { b(); }

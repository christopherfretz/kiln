void b() asm("sym");
void c() asm("sym");
void x() __attribute__((alias("sym")));

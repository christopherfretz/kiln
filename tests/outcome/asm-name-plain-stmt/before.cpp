namespace legacy { int v = 3; }
void touch() { asm volatile("nop" : : : "memory"); }
asm(".text");

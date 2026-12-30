namespace legacy { int v = 3; }
void touch() { asm volatile(".quad _ZN6legacy1vE" : : : "memory"); }

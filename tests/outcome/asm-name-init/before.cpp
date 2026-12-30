namespace legacy { int g() { return 5; } }
int r() asm("_ZN6legacy1gEv");
int (*p)() = &r;

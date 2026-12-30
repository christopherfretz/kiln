namespace legacy { int g() { return 5; } }
int main() { extern int r() asm("_ZN6legacy1gEv"); return r(); }

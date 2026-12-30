namespace legacy { namespace inner { int g() { return 5; } } }
extern int ref() asm("_ZN6legacy5inner1gEv");
int main() { return ref(); }

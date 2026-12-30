namespace legacy { int g() { return 5; } }
inline void f() { asm(".quad _ZN6legacy1gEv"); }

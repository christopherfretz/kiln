namespace legacy { int g() { return 5; } }
struct S { static int r() asm("_ZN6legacy1gEv"); };
int main() { return S::r(); }

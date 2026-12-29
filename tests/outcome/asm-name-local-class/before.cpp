namespace legacy { int g() { return 5; } }
int main() { struct S { static int r() asm("_ZN6legacy1gEv"); }; return S::r(); }

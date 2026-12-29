namespace legacy { int g() { return 5; } }
int main() { struct S { static int r() asm("prefix_ZN6legacyvalue") { return 1; } }; return S::r(); }

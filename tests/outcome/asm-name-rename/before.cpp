namespace legacy { int g() { return 5; } }
int r() asm("prefix_ZN6legacysuffix");
int main() { return r(); }

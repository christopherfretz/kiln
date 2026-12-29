namespace legacy { int g() { return 5; } }
int r() asm("prefix_Zsuffix");
int main() { return r(); }

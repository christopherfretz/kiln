namespace legacy { int v = 3; }
int main() { static int r asm("prefix_ZN6legacyvalue") = 4; return r; }

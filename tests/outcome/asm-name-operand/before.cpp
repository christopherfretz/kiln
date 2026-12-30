namespace legacy { int v = 3; }
int h(int x) { asm volatile("" : : [prefix_ZN6legacyoperand] "r"(x)); return x; }

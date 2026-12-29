namespace legacy { int v = 3; }
int h(int x) { asm volatile("" : : [prefix_Zoperand] "r"(x)); return x; }

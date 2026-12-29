namespace legacy { int g() { return 5; } }
int r() asm("prefix_ZN6legacycall");
int r() { return 6; }

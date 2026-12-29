namespace legacy { int g() { return 5; } }
int r() asm("prefix_Zcall");
int r() { return 6; }

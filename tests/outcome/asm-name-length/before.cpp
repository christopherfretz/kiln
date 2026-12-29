namespace legacy { int v = 1; }
int ref() asm("prefix_ZN5legacy1gEv");
int main() { return ref(); }

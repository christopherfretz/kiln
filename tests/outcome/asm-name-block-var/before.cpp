namespace legacy { int v = 3; }
int main() { extern int r asm("_ZN6legacy1vE"); return r; }

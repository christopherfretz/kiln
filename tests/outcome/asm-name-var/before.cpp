namespace legacy { int v = 3; }
extern int r asm("_ZN6legacy1vE");
int main() { return r; }

namespace legacy { int v = 3; }
struct S { static int r asm("_ZN6legacy1vE"); };
int main() { return S::r; }

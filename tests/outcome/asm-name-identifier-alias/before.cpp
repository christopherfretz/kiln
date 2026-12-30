namespace legacy { int v = 3; }
extern "C" { int x = 1; }
int main() { extern int _ZN6legacy1vE __attribute__((alias("x"))); return _ZN6legacy1vE; }

namespace legacy { int v = 3; }
int main() { extern int q __attribute__((alias("_ZN6legacy1vE"))); return q; }

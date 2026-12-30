namespace legacy { int g() { return 5; } }
struct S { friend int fr(S) asm("_ZN6legacy1gEv"); };
int main() { return fr(S{}); }

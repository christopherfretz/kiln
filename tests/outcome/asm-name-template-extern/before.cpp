namespace legacy { int v = 3; }
template<class T> int f() { extern int x asm("_ZN6legacy1vE"); return x; }
int main() { return f<int>(); }

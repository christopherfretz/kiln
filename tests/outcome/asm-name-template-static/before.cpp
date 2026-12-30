namespace legacy { int g() { return 5; } }
template<class T> int f() { static int x asm("_ZN6legacy1vEx") = 2; return x; }
int main() { return f<int>(); }

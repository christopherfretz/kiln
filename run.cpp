int g(int x) { return x; }
int f() { int r; { int g(int x = 1); r = g() * 10; } { int g(int x = 2); r += g(); } return r; }
int main() { return f(); }   // 12

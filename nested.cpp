int g(int x) { return x; }
int main() { int g(int x = 1); int r = g() * 10; { int g(int x = 2); r += g(); } return r; }   // 12 ([dcl.fct.default]/4)

int g(int x = 1);
int main() { int g(int x = 2); return g() * 10 + ::g(); }   // 21
int g(int x) { return x; }

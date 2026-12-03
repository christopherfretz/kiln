extern "C" int printf(const char*, ...);
int u1(); int u2();
int main() { int a = u1(), b = u2(); printf("%d %d\n", a, b); }
